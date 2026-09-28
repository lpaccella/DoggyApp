import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const saveMock = vi.mocked(save);
const admin = { id: 'admin', username: 'owner', role: 'Admin' };
const employee = { id: 'employee', username: 'worker', role: 'Empleado' };
const config = { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 };
const adminSnapshot = { products: [], inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], suppliers: [], imports: [], config, backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [] };
const employeeSnapshot = { products: [], quick_product_ids: [], suppliers: [], config, active_shift: null };

beforeEach(() => {
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind } = args as { kind: string };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: admin } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return adminSnapshot as never;
    if (kind === 'csv_export_save') return { ok: true } as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
  saveMock.mockReset();
});
afterEach(() => cleanup());

it('muestra las dos exportaciones Admin y no invoca Rust al cancelar', async () => {
  const actor = userEvent.setup();
  saveMock.mockResolvedValueOnce(null).mockResolvedValueOnce('/tmp/catalogo.csv').mockResolvedValueOnce('/tmp/inventario.csv');
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  await actor.click(screen.getByRole('button', { name: 'Exportar CSV' }));
  expect(await screen.findByText('Exportación cancelada. No se creó ningún archivo.')).toBeInTheDocument();
  expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'csv_export_save')).toBe(false);
  await actor.click(screen.getByRole('button', { name: 'Exportar CSV' }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'csv_export_save', payload: expect.objectContaining({ kind: 'catalogo', path: '/tmp/catalogo.csv' }) }));
  expect(await screen.findByText('CSV guardado en el destino elegido.')).toBeInTheDocument();
  await actor.click(screen.getByRole('button', { name: 'Inventario' }));
  await actor.click(screen.getByRole('button', { name: 'Exportar CSV' }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'csv_export_save', payload: expect.objectContaining({ kind: 'inventario', path: '/tmp/inventario.csv' }) }));
  expect(saveMock).toHaveBeenCalledTimes(3);
});

it('no muestra Exportar CSV al Empleado', async () => {
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind } = args as { kind: string };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: employee } as never;
    if (kind === 'snapshot') return employeeSnapshot as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  expect(screen.queryByRole('button', { name: 'Exportar CSV' })).not.toBeInTheDocument();
  expect(saveMock).not.toHaveBeenCalled();
});

it('muestra el error de guardado sin anunciar éxito', async () => {
  const base = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (command, args) => {
    if ((args as { kind: string }).kind === 'csv_export_save') throw new Error('El archivo ya existe');
    return base(command, args);
  });
  saveMock.mockResolvedValueOnce('/tmp/existing.csv');
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  await actor.click(screen.getByRole('button', { name: 'Exportar CSV' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('El archivo ya existe');
  expect(screen.queryByText('CSV guardado en el destino elegido.')).not.toBeInTheDocument();
});
