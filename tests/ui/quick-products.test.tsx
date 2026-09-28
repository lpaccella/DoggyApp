import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const products = [
  { id: 'food', name: 'Alimento', code: 'FOOD', barcode: '', price: 1000, cash_price: 900, unit: 'unidad', stock: 2000, active: 1 },
  { id: 'empty', name: 'Arena', code: 'SAND', barcode: '', price: 500, unit: 'unidad', stock: 0, active: 1 },
  { id: 'inactive', name: 'Correa', code: 'LEASH', barcode: '', price: 700, unit: 'unidad', stock: 1000, active: 0 },
];
const user = { id: 'employee', username: 'luis', role: 'Empleado' };
const employeeSnapshot = { products, quick_product_ids: ['food', 'empty', 'inactive'], suppliers: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 }, active_shift: { business_date: '2026-09-24', shift: 'manana', opened_at: '2026-09-24' } };

beforeEach(() => {
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind } = args as { kind: string };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user } as never;
    if (kind === 'snapshot') return employeeSnapshot as never;
    if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => cleanup());

it('Empleado ve venta y efectivo en Productos sin recibir coste ni ajuste múltiple', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const catalog = screen.getByRole('heading', { name: /Catálogo/ }).closest('section')!;
  const food = within(catalog).getByText('Alimento').closest('tr')!;
  expect(within(food).getByText('Venta: 10,00 EUR')).toBeInTheDocument();
  expect(within(food).getByText('Efectivo: 9,00 EUR')).toBeInTheDocument();
  const arena = within(catalog).getByText('Arena').closest('tr')!;
  expect(within(arena).getByText('Efectivo: 5,00 EUR (usa venta)')).toBeInTheDocument();
  expect(within(catalog).queryByText(/Coste:/)).not.toBeInTheDocument();
  expect(screen.queryByRole('region', { name: 'Subida porcentual de varios productos' })).not.toBeInTheDocument();
  expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind.startsWith('product_percentage_batch'))).toBe(false);
});

it('frecuentes usan el carrito existente y bloquean agotados, inactivos y duplicados', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Ventas' }));
  const grid = (await screen.findByRole('heading', { name: 'Productos frecuentes' })).closest('.quick-sale')!;
  expect(within(grid).getByRole('button', { name: /Arena/ })).toBeDisabled();
  expect(within(grid).getByRole('button', { name: /Correa/ })).toBeDisabled();
  await actor.click(within(grid).getByRole('button', { name: /Alimento/ }));
  expect(screen.getByLabelText('Cantidad de Alimento')).toHaveValue('1');
  expect(within(grid).getByRole('button', { name: /Alimento/ })).toBeDisabled();
  expect(screen.getByRole('button', { name: /Alimento.*FOOD/ })).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Guardar productos frecuentes' })).not.toBeInTheDocument();
  expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'sale')).toBe(false);
});

it('Admin guarda solo IDs y ve el estado persistido', async () => {
  const admin = { id: 'owner', username: 'owner', role: 'Admin' };
  let quickIds: string[] = [];
  const snapshot = () => ({ products, sales: [], cash_sessions: [], supplier_receipts: [], imports: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3, quick_product_ids: quickIds }, backup_destination: null, last_backup: null, backup_error: null, attachments: [] });
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: { quick_product_ids?: string[] } };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: admin } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return snapshot() as never;
    if (kind === 'quick_products_set') { quickIds = payload.quick_product_ids!; return { quick_product_ids: quickIds } as never; }
    throw new Error(`Unexpected operation: ${kind}`);
  });
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Copias y ajustes' }));
  await actor.selectOptions(screen.getByLabelText('Añadir producto'), 'food');
  await actor.click(screen.getByRole('button', { name: 'Añadir' }));
  await actor.click(screen.getByRole('button', { name: 'Guardar productos frecuentes' }));
  await waitFor(() => expect(screen.getByText('1 guardados en esta tienda')).toBeInTheDocument());
  expect(quickIds).toEqual(['food']);
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'quick_products_set', payload: { quick_product_ids: ['food'], request_key: expect.any(String) } });
  expect(screen.getByRole('button', { name: 'Guardar productos frecuentes' })).toBeDisabled();
});
