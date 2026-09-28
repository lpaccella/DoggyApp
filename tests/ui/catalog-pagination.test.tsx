import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const products = Array.from({ length: 55 }, (_, index) => ({
  id: `product-${index+1}`, name: `Producto ${String(index+1).padStart(3,'0')}`,
  code: `P-${String(index+1).padStart(3,'0')}`, barcode: '', category: 'Prueba',
  price: 1000, cash_price: null, special_price: null, cost: 400,
  stock: 1000, unit: 'unidad', active: 1, supplier_id: null,
}));
const snapshot = () => ({ products, suppliers: [], inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], imports: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 }, backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [] });

beforeEach(() => {
  vi.stubGlobal('scrollTo', vi.fn());
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'owner', username: 'owner', role: 'Admin' } } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return snapshot() as never;
    if (kind === 'product_save') return { id: payload.id } as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

const catalog = () => screen.getByRole('region', { name: 'Catálogo de productos' });
const visibleNames = () => Array.from(catalog().querySelectorAll('tbody tr')).map(row => row.querySelector('td b')?.textContent);

it('dibuja cada producto una sola vez al recorrer las páginas y busca antes de paginar', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = catalog();
  const seen: (string|null|undefined)[] = [];
  for (const [index, size] of [25,25,5].entries()) {
    expect(section).toHaveTextContent(`Página ${index+1} de 3 · 55 resultados`);
    expect(visibleNames()).toHaveLength(size);
    seen.push(...visibleNames());
    if (index<2) await actor.click(within(section).getByRole('button', { name: 'Siguiente' }));
  }
  expect(seen).toEqual(products.map(product => product.name));
  expect(new Set(seen).size).toBe(55);
  expect(within(section).getByRole('button', { name: 'Siguiente' })).toBeDisabled();

  await actor.type(within(section).getByLabelText('Buscar productos'), 'Producto 05');
  expect(section).toHaveTextContent('Página 1 de 1 · 6 resultados');
  expect(visibleNames()).toEqual(products.slice(49,55).map(product => product.name));
  expect(within(section).getByRole('button', { name: 'Anterior' })).toBeDisabled();
  await actor.clear(within(section).getByLabelText('Buscar productos'));
  expect(section).toHaveTextContent('Página 1 de 3 · 55 resultados');
  expect(visibleNames()).toEqual(products.slice(0,25).map(product => product.name));
});

it('reinicia la página al cambiar el tamaño y permite editar desde la última página', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = catalog();
  await actor.click(within(section).getByRole('button', { name: 'Siguiente' }));
  await actor.selectOptions(within(section).getByLabelText('Productos por página'), '50');
  expect(section).toHaveTextContent('Página 1 de 2 · 55 resultados');
  expect(visibleNames()).toEqual(products.slice(0,50).map(product => product.name));
  await actor.click(within(section).getByRole('button', { name: 'Siguiente' }));
  expect(visibleNames()).toEqual(products.slice(50).map(product => product.name));
  const lastRow = within(section).getByText('Producto 055').closest('tr')!;
  await actor.click(within(lastRow).getByRole('button', { name: 'Editar' }));
  expect(screen.getByLabelText('Nombre')).toHaveValue('Producto 055');
  expect(screen.getByLabelText('Código interno')).toHaveValue('P-055');
  await actor.click(screen.getByRole('button', { name: 'Guardar cambios' }));
  expect(invokeMock.mock.calls.some(([, args]) => (args as { kind:string; payload:{id?:string} }).kind==='product_save' && (args as { payload:{id?:string} }).payload.id==='product-55')).toBe(true);
});
