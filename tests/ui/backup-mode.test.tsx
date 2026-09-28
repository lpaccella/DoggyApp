import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const openMock = vi.mocked(open);
const admin = { id: 'owner', username: 'owner', role: 'Admin' };
type CloseStatus = { session_id: string; business_date: string; backed_up: boolean } | null;
let snapshot: ReturnType<typeof baseSnapshot>;
let failModeSave = false;

function baseSnapshot() {
  return {
    products: [], inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], suppliers: [], imports: [],
    config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3, quick_product_ids: [] },
    backup_destination: null as string | null,
    backup_mode: 'every_24_hours' as 'disabled' | 'every_24_hours' | 'after_evening_shift',
    afternoon_backup: null as CloseStatus,
    last_backup: null as string | null,
    backup_error: null as string | null,
    data_path: '', attachments: [],
  };
}

beforeEach(() => {
  snapshot = baseSnapshot();
  failModeSave = false;
  openMock.mockReset();
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, string> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: admin } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return { ...snapshot } as never;
    if (kind === 'telegram_status') return { enabled: false, chat_id: null, token_configured: false } as never;
    if (kind === 'backup_mode_set') {
      if (failModeSave) throw new Error('synthetic failure');
      snapshot.backup_mode = payload.mode as typeof snapshot.backup_mode;
      return { mode: snapshot.backup_mode } as never;
    }
    if (kind === 'backup_destination') {
      snapshot.backup_destination = payload.path;
      return { ok: true } as never;
    }
    if (kind === 'backup') {
      snapshot.last_backup = JSON.stringify({ time: 1_780_000_000, path: '/copias/manual.petbackup' });
      return { path: '/copias/manual.petbackup' } as never;
    }
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => cleanup());

async function backupPanel() {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Copias y ajustes' }));
  return { actor, panel: within(screen.getByRole('heading', { name: 'Una copia para estar tranquilo' }).closest('section')!) };
}

it('cambia el modo con el payload exacto y explica que falta una carpeta', async () => {
  const { actor, panel } = await backupPanel();
  const selector = panel.getByLabelText('Modo de copia automática');
  expect(selector).toHaveValue('every_24_hours');
  expect(panel.getByText(/Copia automática cada 24 horas/)).toBeInTheDocument();
  await actor.selectOptions(selector, 'after_evening_shift');
  await actor.click(panel.getByRole('button', { name: 'Guardar modo de copia' }));
  await waitFor(() => expect(selector).toHaveValue('after_evening_shift'));
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'backup_mode_set', payload: { mode: 'after_evening_shift' } });
  expect(panel.getByText(/Elige una carpeta de destino/)).toBeInTheDocument();
  expect(panel.getByRole('button', { name: 'Crear copia ahora' })).toBeDisabled();
  expect(panel.queryByText(/Copia completada y verificada/)).not.toBeInTheDocument();
  openMock.mockResolvedValueOnce('/copias' as never);
  await actor.click(panel.getByRole('button', { name: 'Elegir carpeta' }));
  await waitFor(() => expect(panel.getByText('/copias')).toBeInTheDocument());
  expect(panel.getByRole('button', { name: 'Crear copia ahora' })).toBeEnabled();
});

it('distingue el cierre pendiente de una copia verificada por Rust', async () => {
  snapshot.backup_mode = 'after_evening_shift';
  snapshot.backup_destination = '/copias';
  snapshot.afternoon_backup = { session_id: 'shift-1', business_date: '2026-09-28', backed_up: false };
  snapshot.last_backup = JSON.stringify({ time: 1_780_000_000, path: '/copias/manual.petbackup' });
  let view = await backupPanel();
  expect(view.panel.getByText(/Copia pendiente/)).toBeInTheDocument();
  expect(view.panel.queryByText(/Copia completada y verificada/)).not.toBeInTheDocument();
  cleanup();
  snapshot.last_backup = JSON.stringify({ time: 1_780_000_000, path: '/copias/DoggyApp-afternoon-confirmado.petbackup' });
  snapshot.afternoon_backup = { ...snapshot.afternoon_backup, backed_up: true };
  view = await backupPanel();
  expect(view.panel.getByText(/Copia completada y verificada/)).toBeInTheDocument();
  expect(view.panel.queryByText(/Copia pendiente/)).not.toBeInTheDocument();
});

it('muestra el fallo sin anunciar la copia como completada y conserva el cierre pendiente', async () => {
  snapshot.backup_mode = 'after_evening_shift';
  snapshot.backup_destination = '/copias';
  snapshot.afternoon_backup = { session_id: 'shift-1', business_date: '2026-09-28', backed_up: false };
  snapshot.backup_error = 'El destino de las copias no está disponible';
  const { panel } = await backupPanel();
  expect(panel.getByText(/Hubo un error de copia y el cierre sigue pendiente de reintento/)).toBeInTheDocument();
  expect(panel.queryByText(/Copia completada y verificada/)).not.toBeInTheDocument();
  expect(panel.getByRole('button', { name: 'Crear copia ahora' })).toBeEnabled();
});

it('mantiene la copia manual disponible en modo desactivado y no confirma un cambio fallido', async () => {
  snapshot.backup_mode = 'disabled';
  snapshot.backup_destination = '/copias';
  const { actor, panel } = await backupPanel();
  expect(panel.getByText(/Las copias automáticas están desactivadas/)).toBeInTheDocument();
  expect(panel.getByRole('button', { name: 'Crear copia ahora' })).toBeEnabled();
  await actor.click(panel.getByRole('button', { name: 'Crear copia ahora' }));
  await waitFor(() => expect(panel.getByText('/copias/manual.petbackup')).toBeInTheDocument());
  expect(invokeMock.mock.calls.some(([, args]) => args?.kind === 'backup')).toBe(true);
  failModeSave = true;
  await actor.selectOptions(panel.getByLabelText('Modo de copia automática'), 'every_24_hours');
  await actor.click(panel.getByRole('button', { name: 'Guardar modo de copia' }));
  expect(await panel.findByText(/No se pudo guardar el modo de copia/)).toBeInTheDocument();
  expect(snapshot.backup_mode).toBe('disabled');
  expect(panel.queryByText('Modo de copia guardado.')).not.toBeInTheDocument();
});
