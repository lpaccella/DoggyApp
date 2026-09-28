import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
beforeEach(() => {
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind } = args as { kind: string };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'owner', username: 'owner', role: 'Admin' } } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return {
      products: [], inventory_capital: '0', movements: [],
      sales: [{ id: 'sale-1', created_at: '2026-09-24 09:00:00', total: 1000, payment: 'tarjeta_debito' }],
      sale_lines: [], returns: [],
      cash_sessions: [{ id: 'cash-1', business_date: '2026-09-24', shift: 'manana', opened_at: '2026-09-24 08:00:00', closed_at: null, opening: 0, live_expected: 1000, expected: null, counted: null }],
      cash_movements: [{ id: 'move-1', session_id: 'cash-1', created_at: '2026-09-24 09:00:00', kind: 'venta', reason: 'Cobro de venta', amount: 1000 }],
      suppliers: [], imports: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 },
      backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [],
    } as never;
    if (kind === 'sales_history') return {
      sales: [{ id: 'sale-2', created_at: '2026-09-24 10:00:00', total: 500, payment: 'tarjeta_credito' }],
      sale_lines: [], returns: [], return_lines: [], total: 1,
    } as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => cleanup());

it('muestra pagos y operaciones con nombres legibles en Inicio, Caja y Ventas', async () => {
  const actor = userEvent.setup();
  render(<App />);
  expect(await screen.findByText('Tarjeta de débito')).toBeInTheDocument();
  await actor.click(screen.getByRole('button', { name: 'Caja' }));
  expect(await screen.findByText('Venta')).toBeInTheDocument();
  await actor.click(screen.getByRole('button', { name: /Ventas/ }));
  expect(await screen.findByRole('cell', { name: 'Tarjeta de crédito' })).toBeInTheDocument();
  expect(screen.getByRole('option', { name: 'Efectivo' })).toHaveValue('efectivo');
  expect(screen.getByRole('option', { name: 'Tarjeta de débito' })).toHaveValue('tarjeta_debito');
});
