import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const admin = { id: 'admin-1', username: 'ana', role: 'Admin' };
const employee = { id: 'employee-1', username: 'luis', role: 'Empleado' };
const config = { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3, quick_product_ids: [] };
const adminSnapshot = {
  products: [], sales: [], cash_sessions: [], supplier_receipts: [], imports: [],
  config, backup_destination: null, last_backup: null, backup_error: null,
  attachments: [], data_path: '',
};
const employeeSnapshot = { products: [], quick_product_ids: [], suppliers: [], config, active_shift: null };
type Status = { enabled: boolean; chat_id: string | null; token_configured: boolean };

function mockAdmin(initial: Status = { enabled: false, chat_id: null, token_configured: false }) {
  let status = initial;
  invokeMock.mockImplementation(async (command, args) => {
    const { kind, payload } = (args ?? {}) as { kind?: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: admin } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return adminSnapshot as never;
    if (kind === 'telegram_status') return status as never;
    if (kind === 'telegram_settings_set') {
      status = { enabled: payload.enabled as boolean, chat_id: (payload.chat_id as string) ?? status.chat_id, token_configured: Boolean(payload.token) || status.token_configured };
      return status as never;
    }
    if (kind === 'telegram_link_start') return { code: 'DOGGY-CODIGO-SINTETICO', expires_in_seconds: 600 } as never;
    if (kind === 'telegram_link_check') {
      status = { ...status, chat_id: '444' };
      return { linked: true, status } as never;
    }
    if (kind === 'telegram_test_send') return { sent: true } as never;
    throw new Error(`Unexpected operation: ${command}/${kind}`);
  });
}

async function openAdminSettings(actor: ReturnType<typeof userEvent.setup>) {
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Copias y ajustes' }));
  return within(await screen.findByRole('region', { name: 'Ajustes de Telegram' }));
}

beforeEach(() => { invokeMock.mockReset(); });
afterEach(() => cleanup());

it('Admin guarda token y chat ID, activa la configuración y solo ve el estado seguro', async () => {
  mockAdmin();
  const actor = userEvent.setup();
  const panel = await openAdminSettings(actor);
  expect(await panel.findByText('Configuración desactivada')).toBeInTheDocument();
  expect(panel.getByText('Token: Sin configurar')).toBeInTheDocument();
  const secret = 'token-sintetico-123';
  await actor.type(panel.getByLabelText(/Token del bot/), secret);
  await actor.type(panel.getByLabelText('Chat ID manual'), '123456789');
  await actor.click(panel.getByLabelText('Activar Telegram'));
  await actor.click(panel.getByRole('button', { name: 'Guardar ajustes de Telegram' }));
  await waitFor(() => expect(panel.getByText('Configuración activada')).toBeInTheDocument());
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'telegram_settings_set', payload: { enabled: true, token: secret, chat_id: '123456789' } });
  expect(panel.getByText('Token: Configurado')).toBeInTheDocument();
  expect(panel.getByText('Destinatario: 123456789')).toBeInTheDocument();
  expect(panel.getByRole('status')).toHaveTextContent('Ajustes de Telegram guardados.');
  expect(panel.getByLabelText(/Token del bot/)).toHaveValue('');
  expect(panel.queryByText(secret)).not.toBeInTheDocument();
  expect(JSON.stringify(window.localStorage)).not.toContain(secret);
});

it('guía la vinculación, activa el chat verificado y envía una prueba', async () => {
  mockAdmin({ enabled: false, chat_id: null, token_configured: true });
  const actor = userEvent.setup();
  const panel = await openAdminSettings(actor);
  await panel.findByText('Token: Configurado');
  await actor.click(panel.getByRole('button', { name: 'Generar código' }));
  expect(await panel.findByText(/DOGGY-CODIGO-SINTETICO/)).toBeInTheDocument();
  await actor.click(panel.getByRole('button', { name: 'Comprobar código' }));
  expect(await panel.findByText('Destinatario: 444')).toBeInTheDocument();
  expect(panel.getByText(/Chat vinculado/)).toBeInTheDocument();
  await actor.click(panel.getByLabelText('Activar Telegram'));
  await actor.click(panel.getByRole('button', { name: 'Guardar ajustes de Telegram' }));
  expect(await panel.findByText('Configuración activada')).toBeInTheDocument();
  await actor.click(panel.getByRole('button', { name: 'Enviar prueba' }));
  expect(await panel.findByText('Prueba enviada al chat configurado.')).toBeInTheDocument();
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'telegram_link_check', payload: {} });
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'telegram_test_send', payload: {} });
});

it('conserva la entrada manual si getUpdates falla y muestra un error sin secretos', async () => {
  mockAdmin({ enabled: false, chat_id: null, token_configured: true });
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (command, args) => {
    if (args?.kind === 'telegram_link_check') throw new Error('synthetic-private-token in URL');
    return original(command, args);
  });
  const actor = userEvent.setup();
  const panel = await openAdminSettings(actor);
  await panel.findByText('Token: Configurado');
  await actor.click(panel.getByRole('button', { name: 'Generar código' }));
  await actor.click(panel.getByRole('button', { name: 'Comprobar código' }));
  expect(await panel.findByRole('alert')).toHaveTextContent('chat ID manualmente');
  expect(panel.queryByText(/synthetic-private-token/)).not.toBeInTheDocument();
  await actor.type(panel.getByLabelText('Chat ID manual'), '777');
  await actor.click(panel.getByLabelText('Activar Telegram'));
  await actor.click(panel.getByRole('button', { name: 'Guardar ajustes de Telegram' }));
  expect(await panel.findByText('Destinatario: 777')).toBeInTheDocument();
});

it('permite desactivar y sustituir el token sin volver a mostrarlo', async () => {
  mockAdmin({ enabled: true, chat_id: '123456789', token_configured: true });
  const actor = userEvent.setup();
  const panel = await openAdminSettings(actor);
  expect(await panel.findByText('Configuración activada')).toBeInTheDocument();
  expect(panel.getByLabelText(/Token del bot/)).toHaveValue('');
  await actor.type(panel.getByLabelText(/Token del bot/), 'nuevo-token-sintetico');
  await actor.click(panel.getByLabelText('Activar Telegram'));
  await actor.click(panel.getByRole('button', { name: 'Guardar ajustes de Telegram' }));
  await waitFor(() => expect(panel.getByText('Configuración desactivada')).toBeInTheDocument());
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'telegram_settings_set', payload: { enabled: false, token: 'nuevo-token-sintetico', chat_id: '123456789' } });
  expect(panel.getByLabelText(/Token del bot/)).toHaveValue('');
  expect(panel.getByText('Token: Configurado')).toBeInTheDocument();
  expect(panel.queryByText('nuevo-token-sintetico')).not.toBeInTheDocument();
});

it('muestra un error genérico si falla el guardado y limpia el campo secreto', async () => {
  mockAdmin();
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (command, args) => {
    if (args?.kind === 'telegram_settings_set') throw new Error('token-sintetico-privado: error interno');
    return original(command, args);
  });
  const actor = userEvent.setup();
  const panel = await openAdminSettings(actor);
  await panel.findByText('Configuración desactivada');
  await actor.type(panel.getByLabelText(/Token del bot/), 'token-sintetico-privado');
  await actor.type(panel.getByLabelText('Chat ID manual'), '123456789');
  await actor.click(panel.getByRole('button', { name: 'Guardar ajustes de Telegram' }));
  expect(await panel.findByRole('alert')).toHaveTextContent('No se pudo guardar la configuración de Telegram');
  expect(panel.queryByText(/error interno/)).not.toBeInTheDocument();
  expect(panel.getByLabelText(/Token del bot/)).toHaveValue('');
  expect(panel.getByText('Token: Sin configurar')).toBeInTheDocument();
});

it('Empleado no ve los ajustes ni invoca las operaciones de Telegram', async () => {
  invokeMock.mockImplementation(async (command, args) => {
    const { kind } = (args ?? {}) as { kind?: string };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: employee } as never;
    if (kind === 'snapshot') return employeeSnapshot as never;
    throw new Error(`Unexpected operation: ${command}/${kind}`);
  });
  render(<App />);
  expect(await screen.findByRole('button', { name: 'Ventas' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Copias y ajustes' })).not.toBeInTheDocument();
  expect(screen.queryByRole('region', { name: 'Ajustes de Telegram' })).not.toBeInTheDocument();
  expect(invokeMock.mock.calls.some(([, args]) => String(args?.kind).startsWith('telegram_'))).toBe(false);
});
