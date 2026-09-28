import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const admin = { id: 'owner', username: 'owner', role: 'Admin' };
let suppliers: { id: string; name: string; phone: string; email: string; notes: string }[];
let products: Record<string, unknown>[];
let currentUser = admin;

function snapshot() {
  const shared = { products: products.map(product => ({ ...product })), suppliers: suppliers.map(supplier => ({ ...supplier })), config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 } };
  if (currentUser.role === 'Empleado') return { ...shared, quick_product_ids: [], active_shift: null };
  return { ...shared, inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], imports: [], backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [] };
}

beforeEach(() => {
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  currentUser = admin;
  suppliers = [
    { id: 'supplier-north', name: 'Distribuidora Norte', phone: '', email: '', notes: '' },
    { id: 'supplier-south', name: 'Distribuidora Sur', phone: '', email: '', notes: '' },
  ];
  products = [];
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, string> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: currentUser } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return snapshot() as never;
    if (kind === 'product_save') {
      const id = payload.id || `product-${products.length + 1}`;
      const previous = products.find(product => product.id === id);
      const product = { ...previous, ...payload, id, price: 1000, cost: 400, stock: 0, active: 1, supplier_id: payload.supplier_id || null };
      products = [...products.filter(item => item.id !== id), product];
      return { id } as never;
    }
    if (kind === 'supplier_save') {
      suppliers = suppliers.map(supplier => supplier.id === payload.id ? { ...supplier, name: payload.name } : supplier);
      return { id: payload.id } as never;
    }
    if (kind === 'stock_adjust') return { ok: true } as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function catalog() {
  return screen.getByRole('heading', { name: /Tu catálogo/ }).closest('section')!;
}
function productRow() {
  return within(catalog()).getByText('Alimento').closest('tr')!;
}
function inventoryForm() {
  return screen.getByRole('heading', { name: 'Registrar movimiento' }).closest('section')!;
}
function inventoryProducts() {
  return within(within(inventoryForm()).getByLabelText('Producto')).getAllByRole('option').map(option => option.textContent);
}
function inventoryFixture() {
  products = [
    { id: 'north-product', name: 'Alimento Norte', code: 'N-1', unit: 'unidad', stock: 2000, supplier_id: 'supplier-north' },
    { id: 'south-product', name: 'Alimento Sur', code: 'S-1', unit: 'unidad', stock: 3000, supplier_id: 'supplier-south' },
    { id: 'unassigned-product', name: 'Correa', code: 'C-1', unit: 'unidad', stock: 1000, supplier_id: null },
  ];
}

it('muestra todos los productos con el filtro inicial', async () => {
  inventoryFixture();
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Inventario' }));
  const form = inventoryForm();
  expect(within(form).getByLabelText('Proveedor de referencia')).toHaveValue('all');
  expect(inventoryProducts()).toEqual(['Seleccionar…', 'Alimento Norte · 2 unidad', 'Alimento Sur · 3 unidad', 'Correa · 1 unidad']);
});

it('filtra por proveedor concreto, limpia un producto oculto y envía el product_id elegido', async () => {
  inventoryFixture();
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Inventario' }));
  const form = inventoryForm();
  const filter = within(form).getByLabelText('Proveedor de referencia');
  const product = within(form).getByLabelText('Producto');
  await user.selectOptions(product, 'north-product');
  await user.selectOptions(filter, 'supplier:supplier-south');
  expect(inventoryProducts()).toEqual(['Seleccionar…', 'Alimento Sur · 3 unidad']);
  expect(product).toHaveValue('');
  await user.type(within(form).getByLabelText(/^Cantidad/), '1');
  await user.type(within(form).getByLabelText('Motivo'), 'Recuento');
  await user.click(within(form).getByRole('button', { name: 'Guardar movimiento' }));
  expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'stock_adjust')).toBe(false);
  await user.selectOptions(product, 'south-product');
  await user.click(within(form).getByRole('button', { name: 'Guardar movimiento' }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'stock_adjust', payload: expect.objectContaining({ product_id: 'south-product', quantity: '1', reason: 'Recuento' }) }));
});

it('filtra productos sin proveedor y limpia una selección asignada', async () => {
  inventoryFixture();
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Inventario' }));
  const form = inventoryForm();
  const filter = within(form).getByLabelText('Proveedor de referencia');
  const product = within(form).getByLabelText('Producto');
  await user.selectOptions(product, 'north-product');
  await user.selectOptions(filter, 'none');
  expect(inventoryProducts()).toEqual(['Seleccionar…', 'Correa · 1 unidad']);
  expect(product).toHaveValue('');
  await user.selectOptions(product, 'unassigned-product');
  expect(product).toHaveValue('unassigned-product');
});

it('crea sin proveedor, asocia, cambia y retira la referencia desde el formulario', async () => {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Productos' }));
  const selector = () => screen.getByLabelText('Proveedor de referencia');
  expect(within(selector()).getByRole('option', { name: 'Sin proveedor' })).toHaveValue('');
  expect(selector()).toHaveValue('');
  await user.type(screen.getByLabelText('Nombre'), 'Alimento');
  await user.type(screen.getByLabelText('Código interno'), 'ALI-1');
  await user.click(screen.getByRole('button', { name: '＋ Crear producto' }));
  await waitFor(() => expect(within(catalog()).getByText('Alimento')).toBeInTheDocument());
  expect(within(productRow()).queryByText(/Proveedor:/)).not.toBeInTheDocument();
  const saves = () => invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'product_save');
  expect((saves()[0][1] as { payload: Record<string, string> }).payload.supplier_id).toBe('');

  await user.click(within(productRow()).getByRole('button', { name: 'Editar' }));
  expect(selector()).toHaveValue('');
  await user.selectOptions(selector(), 'supplier-north');
  await user.click(screen.getByRole('button', { name: 'Guardar cambios' }));
  await waitFor(() => expect(within(productRow()).getByText('Proveedor: Distribuidora Norte')).toBeInTheDocument());
  expect((saves()[1][1] as { payload: Record<string, string> }).payload.supplier_id).toBe('supplier-north');

  await user.click(within(productRow()).getByRole('button', { name: 'Editar' }));
  expect(selector()).toHaveValue('supplier-north');
  await user.selectOptions(selector(), 'supplier-south');
  await user.click(screen.getByRole('button', { name: 'Guardar cambios' }));
  await waitFor(() => expect(within(productRow()).getByText('Proveedor: Distribuidora Sur')).toBeInTheDocument());
  expect(within(productRow()).queryByText('Proveedor: Distribuidora Norte')).not.toBeInTheDocument();

  await user.click(within(productRow()).getByRole('button', { name: 'Editar' }));
  expect(selector()).toHaveValue('supplier-south');
  await user.selectOptions(selector(), '');
  await user.click(screen.getByRole('button', { name: 'Guardar cambios' }));
  await waitFor(() => expect(within(productRow()).queryByText(/Proveedor:/)).not.toBeInTheDocument());
  expect((saves()[3][1] as { payload: Record<string, string> }).payload.supplier_id).toBe('');

  await user.type(screen.getByLabelText('Nombre'), 'Correa');
  await user.type(screen.getByLabelText('Código interno'), 'COR-1');
  await user.selectOptions(selector(), 'supplier-north');
  await user.click(screen.getByRole('button', { name: '＋ Crear producto' }));
  const correa = within(catalog()).getByText('Correa').closest('tr')!;
  expect(within(correa).getByText('Proveedor: Distribuidora Norte')).toBeInTheDocument();
  expect((saves()[4][1] as { payload: Record<string, string> }).payload.supplier_id).toBe('supplier-north');
});

it('muestra el nombre vigente del proveedor y su referencia en el catálogo de Empleado', async () => {
  products = [{ id: 'product-1', name: 'Alimento', code: 'ALI-1', barcode: '', category: 'Comida', price: 1000, cash_price: 900, special_price: 800, cost: 400, unit: 'unidad', stock: 1000, active: 1, supplier_id: 'supplier-north' }];
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Productos' }));
  expect(within(productRow()).getByText('Proveedor: Distribuidora Norte')).toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Proveedores' }));
  const supplierRow = screen.getByText('Distribuidora Norte').closest('tr')!;
  await user.click(within(supplierRow).getByRole('button', { name: 'Editar' }));
  await user.clear(screen.getByLabelText('Nombre'));
  await user.type(screen.getByLabelText('Nombre'), 'Distribuidora Actualizada');
  await user.click(screen.getByRole('button', { name: 'Guardar proveedor' }));
  await user.click(screen.getByRole('button', { name: 'Productos' }));
  expect(within(productRow()).getByText('Proveedor: Distribuidora Actualizada')).toBeInTheDocument();
  expect(within(productRow()).queryByText('Proveedor: Distribuidora Norte')).not.toBeInTheDocument();

  cleanup();
  currentUser = { id: 'employee', username: 'luis', role: 'Empleado' };
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Productos' }));
  const employeeCatalog = screen.getByRole('heading', { name: /Catálogo/ }).closest('section')!;
  const row = within(employeeCatalog).getByText('Alimento').closest('tr')!;
  expect(within(row).getByText('Proveedor: Distribuidora Actualizada')).toBeInTheDocument();
  expect(within(employeeCatalog).queryByText(/Coste:/)).not.toBeInTheDocument();
  expect(screen.queryByLabelText('Proveedor de referencia')).not.toBeInTheDocument();
});
