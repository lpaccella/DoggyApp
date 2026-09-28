import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));
const invokeMock = vi.mocked(invoke);
const confirmMock = vi.mocked(confirm);
const admin = { id: 'owner', username: 'owner', role: 'Admin' };
const product = { id: 'food', name: 'Alimento', code: 'FOOD', barcode: '', category: 'Pienso', supplier_id: null as string|null, price: 1000, cost: 400, cash_price: 900, special_price: 800, stock: 2000, unit: 'unidad', active: 1 };
const other = { ...product, id: 'other', name: 'Arena', code: 'SAND' };
let products: typeof product[];
let suppliers: {id:string;name:string}[];
let previewError: string | null;
let confirmError: string | null;
let batchPreviewError: string | null;
let batchConfirmError: string | null;
const snapshot = () => ({ products, inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], suppliers, imports: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 }, backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [] });
const calls = (kind: string) => invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === kind);

beforeEach(() => {
  products = [{ ...product }, { ...other }];
  suppliers = [];
  previewError = null;
  confirmError = null;
  batchPreviewError = null;
  batchConfirmError = null;
  vi.stubGlobal('scrollTo', vi.fn());
  confirmMock.mockReset().mockResolvedValue(true);
  invokeMock.mockReset().mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: admin } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return snapshot() as never;
    if (kind === 'product_percentage_preview') {
      if (previewError) throw new Error(previewError);
      return { ...payload, original_cents: 1000, new_cents: 777, currency: 'EUR' } as never;
    }
    if (kind === 'product_percentage_confirm') {
      if (confirmError) throw new Error(confirmError);
      products = products.map(row => row.id === payload.product_id ? { ...row, [String(payload.field)]: 777 } : row);
      return { product_id: payload.product_id, field: payload.field, original_cents: 1000, new_cents: 777, currency: 'EUR' } as never;
    }
    if (kind === 'product_percentage_batch_preview') {
      if (batchPreviewError) throw new Error(batchPreviewError);
      const field = String(payload.field);
      const direction = String(payload.direction);
      return { field, direction, percentage: payload.percentage, currency: 'EUR', items: (payload.product_ids as string[]).map(id => {
        const row = products.find(product => product.id === id)!;
        const original_cents = Number(row[field as keyof typeof row]);
        return { product_id: id, name: row.name, code: row.code, original_cents, new_cents: original_cents + (direction === 'decrease' ? -100 : 100) };
      }) } as never;
    }
    if (kind === 'product_percentage_batch_confirm') {
      if (batchConfirmError) throw new Error(batchConfirmError);
      const field = String(payload.field);
      const items = payload.items as { product_id: string; original_cents: number }[];
      products = products.map(row => {
        const item = items.find(item => item.product_id === row.id);
        return item ? { ...row, [field]: item.original_cents + (payload.direction === 'decrease' ? -100 : 100) } : row;
      });
      return { field, direction: payload.direction, currency: payload.currency, items } as never;
    }
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

async function editFirst() {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  await actor.click(screen.getAllByRole('button', { name: 'Editar' })[0]);
  const section = screen.getByLabelText('Ajuste porcentual de un importe');
  return { actor, section };
}

async function preview(actor: ReturnType<typeof userEvent.setup>, section: HTMLElement) {
  await actor.type(within(section).getByLabelText(/^Porcentaje/), '10,5');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByText('Importe propuesto:');
}

it('muestra exclusivamente los importes y la moneda devueltos por Rust', async () => {
  const { actor, section } = await editFirst();
  await preview(actor, section);
  expect(within(section).getByText('10,00 EUR')).toBeInTheDocument();
  expect(within(section).getByText('7,77 EUR')).toBeInTheDocument();
  expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'product_percentage_preview', payload: { product_id: 'food', field: 'price', direction: 'increase', percentage: '10,5' } });
  expect(calls('product_percentage_confirm')).toHaveLength(0);
});

it('permite cancelar la vista previa y rechazar la confirmación sin guardar', async () => {
  const { actor, section } = await editFirst();
  await preview(actor, section);
  await actor.click(within(section).getByRole('button', { name: 'Cancelar vista previa' }));
  expect(within(section).queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar ajuste' });
  confirmMock.mockResolvedValueOnce(false);
  await actor.click(within(section).getByRole('button', { name: 'Aplicar ajuste' }));
  expect(confirmMock).toHaveBeenCalledTimes(1);
  expect(calls('product_percentage_confirm')).toHaveLength(0);
});

it('confirma solo un campo, recarga datos y cierra la edición manual', async () => {
  const { actor, section } = await editFirst();
  await actor.selectOptions(within(section).getByLabelText('Importe a ajustar'), 'cost');
  await actor.selectOptions(within(section).getByLabelText('Tipo de ajuste'), 'decrease');
  await preview(actor, section);
  const snapshotsBefore = calls('snapshot').length;
  await actor.click(within(section).getByRole('button', { name: 'Aplicar ajuste' }));
  await waitFor(() => expect(screen.getByRole('heading', { name: 'Nuevo producto' })).toBeInTheDocument());
  expect(calls('snapshot').length).toBeGreaterThan(snapshotsBefore);
  expect(calls('product_percentage_confirm')).toHaveLength(1);
  const payload = (calls('product_percentage_confirm')[0][1] as { payload: Record<string, unknown> }).payload;
  expect(payload).toEqual({ product_id: 'food', field: 'cost', direction: 'decrease', percentage: '10,5', original_cents: 1000, currency: 'EUR', request_key: expect.any(String) });
  expect(products[0]).toMatchObject({ cost: 777, price: 1000, cash_price: 900, special_price: 800, stock: 2000 });
  expect(screen.getByLabelText(/^Precio de venta/)).toHaveValue('0,00');
  expect(calls('product_save')).toHaveLength(0);
});

it('invalida la vista previa al cambiar porcentaje, campo, dirección o producto', async () => {
  const { actor, section } = await editFirst();
  await preview(actor, section);
  await actor.type(within(section).getByLabelText(/^Porcentaje/), '1');
  expect(within(section).queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar ajuste' });
  await actor.selectOptions(within(section).getByLabelText('Importe a ajustar'), 'cash_price');
  expect(within(section).queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar ajuste' });
  await actor.selectOptions(within(section).getByLabelText('Tipo de ajuste'), 'decrease');
  expect(within(section).queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar ajuste' });
  await actor.click(screen.getAllByRole('button', { name: 'Editar' })[1]);
  expect(screen.getByLabelText('Nombre')).toHaveValue('Arena');
  expect(screen.queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  expect(calls('product_percentage_confirm')).toHaveLength(0);
});

it('muestra errores de vista previa y confirmación sin anunciar éxito', async () => {
  const { actor, section } = await editFirst();
  previewError = 'El campo seleccionado no tiene un importe configurado';
  await actor.type(within(section).getByLabelText(/^Porcentaje/), '10');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  expect(await within(section).findByRole('alert')).toHaveTextContent(previewError);
  expect(within(section).queryByRole('button', { name: 'Aplicar ajuste' })).not.toBeInTheDocument();
  previewError = null;
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar ajuste' });
  confirmError = 'La vista previa ha caducado';
  await actor.click(within(section).getByRole('button', { name: 'Aplicar ajuste' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(confirmError);
  expect(screen.queryByText('Importe actualizado.')).not.toBeInTheDocument();
  expect(products[0].price).toBe(1000);
});

it('muestra coste, venta y efectivo a Admin y permite seleccionar varios productos con búsqueda', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const catalog = screen.getByRole('heading', { name: /Tu catálogo/ }).closest('section')!;
  const food = within(catalog).getByText('Alimento').closest('tr')!;
  expect(within(food).getByText('Venta: 10,00 EUR')).toBeInTheDocument();
  expect(within(food).getByText('Efectivo: 9,00 EUR')).toBeInTheDocument();
  expect(within(food).getByText('Coste: 4,00 EUR')).toBeInTheDocument();

  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  const search = within(section).getByLabelText('Buscar productos para la subida');
  await actor.type(search, 'FOOD');
  await actor.click(within(section).getByRole('checkbox', { name: /Alimento/ }));
  await actor.clear(search);
  await actor.type(search, 'SAND');
  await actor.click(within(section).getByRole('checkbox', { name: /Arena/ }));
  expect(within(section).getByText('2 seleccionados')).toBeInTheDocument();
  expect(within(section).getByRole('button', { name: 'Quitar Alimento' })).toBeInTheDocument();
  expect(within(section).getByRole('button', { name: 'Quitar Arena' })).toBeInTheDocument();
  await actor.selectOptions(within(section).getByLabelText('Importe a subir'), 'cost');
  await actor.type(within(section).getByLabelText(/^Porcentaje de subida/), '10,5');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  expect(await within(section).findByText('Vista previa · 2 productos')).toBeInTheDocument();
  expect(calls('product_percentage_batch_preview')).toHaveLength(1);
  expect((calls('product_percentage_batch_preview')[0][1] as { payload: Record<string, unknown> }).payload).toEqual({ product_ids: ['food', 'other'], field: 'cost', direction: 'increase', percentage: '10,5' });
  await actor.click(within(section).getByRole('button', { name: 'Aplicar subida a 2 productos' }));
  await waitFor(() => expect(calls('product_percentage_batch_confirm')).toHaveLength(1));
  expect((calls('product_percentage_batch_confirm')[0][1] as { payload: Record<string, unknown> }).payload).toEqual({ product_ids: ['food', 'other'], field: 'cost', direction: 'increase', percentage: '10,5', currency: 'EUR', items: [{ product_id: 'food', original_cents: 400 }, { product_id: 'other', original_cents: 400 }], request_key: expect.any(String) });
  expect(await within(catalog).findAllByText('Coste: 5,00 EUR')).toHaveLength(2);
  expect(within(section).getByText('0 seleccionados')).toBeInTheDocument();
});

it('invalida la vista previa al elegir bajar, muestra importes y solo confirma la dirección revisada', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  await actor.click(within(section).getByRole('checkbox', { name: /Alimento/ }));
  await actor.type(within(section).getByLabelText(/^Porcentaje de subida/), '10');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar subida a 1 producto' });
  await actor.selectOptions(within(section).getByLabelText('Tipo de ajuste masivo'), 'decrease');
  expect(screen.getByRole('region', { name: 'Bajada porcentual de varios productos' })).toBe(section);
  expect(within(section).queryByText('Vista previa · 1 producto')).not.toBeInTheDocument();
  expect(within(section).getByLabelText('Importe a bajar')).toHaveValue('price');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  const preview = await within(section).findByRole('button', { name: 'Aplicar bajada a 1 producto' });
  expect(within(section).getByText(/Bajada del 10% en precio de venta/)).toBeInTheDocument();
  expect(within(section).getByText('10,00 EUR')).toBeInTheDocument();
  expect(within(section).getByText('9,00 EUR')).toBeInTheDocument();
  expect((calls('product_percentage_batch_preview')[1][1] as { payload: Record<string, unknown> }).payload).toEqual({ product_ids: ['food'], field: 'price', direction: 'decrease', percentage: '10' });
  confirmMock.mockResolvedValueOnce(false);
  await actor.click(preview);
  expect(String(confirmMock.mock.calls[0][0])).toContain('¿Bajar 10% el precio de venta');
  expect(String(confirmMock.mock.calls[0][0])).toContain('Alimento: 10,00 → 9,00 EUR');
  expect(confirmMock.mock.calls[0][1]).toMatchObject({ title: 'Confirmar bajada de importes' });
  expect(calls('product_percentage_batch_confirm')).toHaveLength(0);
  expect(products[0].price).toBe(1000);
  await actor.click(preview);
  await waitFor(() => expect(calls('product_percentage_batch_confirm')).toHaveLength(1));
  expect((calls('product_percentage_batch_confirm')[0][1] as { payload: Record<string, unknown> }).payload).toEqual({ product_ids: ['food'], field: 'price', direction: 'decrease', percentage: '10', currency: 'EUR', items: [{ product_id: 'food', original_cents: 1000 }], request_key: expect.any(String) });
  expect(products[0].price).toBe(900);
});

it('combina búsqueda, categoría y proveedor sin perder la selección total ni aplicar ajustes', async () => {
  suppliers = [{ id: 'a', name: 'Proveedor A' }, { id: 'b', name: 'Proveedor B' }];
  products = [
    { ...product, supplier_id: 'a' },
    { ...other, category: 'Arena', supplier_id: 'a' },
    { ...product, id: 'third', name: 'Alimento junior', code: 'JUNIOR', supplier_id: 'b' },
    { ...product, id: 'fourth', name: 'Alimento suelto', code: 'SUELTO', supplier_id: null },
  ];
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  const search = within(section).getByLabelText('Buscar productos para la subida');
  await actor.selectOptions(within(section).getByLabelText('Categoría para la subida'), 'Pienso');
  await actor.selectOptions(within(section).getByLabelText('Proveedor para la subida'), 'a');
  await actor.type(search, 'FOOD');
  expect(within(section).getByText('1 coincidencia · 0 seleccionados en total')).toBeInTheDocument();
  expect(within(section).getAllByRole('checkbox')).toHaveLength(1);
  await actor.click(within(section).getByRole('button', { name: 'Seleccionar resultados' }));
  expect(within(section).getByText('1 seleccionados')).toBeInTheDocument();
  await actor.clear(search);
  await actor.selectOptions(within(section).getByLabelText('Proveedor para la subida'), 'b');
  expect(within(section).getByText('1 coincidencia · 1 seleccionados en total')).toBeInTheDocument();
  expect(within(section).getByRole('button', { name: 'Quitar Alimento' })).toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Seleccionar resultados' }));
  expect(within(section).getByText('2 seleccionados')).toBeInTheDocument();
  await actor.click(within(section).getByRole('button', { name: 'Quitar resultados' }));
  expect(within(section).getByText('1 seleccionados')).toBeInTheDocument();
  expect(within(section).getByRole('button', { name: 'Quitar Alimento' })).toBeInTheDocument();
  expect(calls('product_percentage_batch_preview')).toHaveLength(0);
  expect(calls('product_percentage_batch_confirm')).toHaveLength(0);
});

it('filtra productos sin proveedor y al cambiar la selección invalida la vista previa', async () => {
  suppliers = [{ id: 'a', name: 'Proveedor A' }];
  products = [{ ...product, supplier_id: 'a' }, { ...other, supplier_id: null }];
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  await actor.selectOptions(within(section).getByLabelText('Proveedor para la subida'), '__none__');
  expect(within(section).getByText('1 coincidencia · 0 seleccionados en total')).toBeInTheDocument();
  expect(within(section).getByRole('checkbox', { name: /Arena/ })).toBeInTheDocument();
  await actor.click(within(section).getByRole('checkbox', { name: /Arena/ }));
  await actor.type(within(section).getByLabelText(/^Porcentaje de subida/), '10');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar subida a 1 producto' });
  await actor.click(within(section).getByRole('button', { name: 'Quitar resultados' }));
  expect(within(section).queryByRole('button', { name: 'Aplicar subida a 1 producto' })).not.toBeInTheDocument();
  expect(within(section).getByText('0 seleccionados')).toBeInTheDocument();
  expect(calls('product_percentage_batch_confirm')).toHaveLength(0);
});

it('recorre todo el catálogo recibido y baja solo los productos sin proveedor filtrados', async () => {
  suppliers = [{ id: 'a', name: 'Proveedor A' }];
  products = Array.from({ length: 55 }, (_, index) => ({
    ...product, id: `item-${index}`, name: `Producto ${String(index).padStart(2, '0')}`,
    code: `P${String(index).padStart(2, '0')}`, supplier_id: index % 2 ? 'a' : null,
    category: index < 40 ? 'Lote' : 'Otros',
  }));
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const catalog = screen.getByRole('region', { name: 'Catálogo de productos' });
  const seen: string[] = [];
  for (const size of [25, 25, 5]) {
    const names = Array.from(catalog.querySelectorAll('tbody tr td:first-child b')).map(cell => cell.textContent!);
    expect(names).toHaveLength(size);
    seen.push(...names);
    if (size !== 5) fireEvent.click(within(catalog).getByRole('button', { name: 'Siguiente' }));
  }
  expect(seen).toEqual(products.map(row => row.name));
  expect(new Set(seen).size).toBe(55);

  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  fireEvent.change(within(section).getByLabelText('Categoría para la subida'), { target: { value: 'Lote' } });
  fireEvent.change(within(section).getByLabelText('Proveedor para la subida'), { target: { value: '__none__' } });
  expect(within(section).getByText('20 coincidencias · 0 seleccionados en total')).toBeInTheDocument();
  fireEvent.click(within(section).getByRole('button', { name: 'Seleccionar resultados' }));
  fireEvent.change(within(section).getByLabelText('Tipo de ajuste masivo'), { target: { value: 'decrease' } });
  fireEvent.change(within(section).getByLabelText(/^Porcentaje de bajada/), { target: { value: '10' } });
  fireEvent.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar bajada a 20 productos' });
  const expectedIds = products.filter((_, index) => index < 40 && index % 2 === 0).map(row => row.id);
  expect((calls('product_percentage_batch_preview')[0][1] as { payload: { product_ids: string[] } }).payload.product_ids).toEqual(expectedIds);
  fireEvent.click(within(section).getByRole('button', { name: 'Aplicar bajada a 20 productos' }));
  await waitFor(() => expect(calls('product_percentage_batch_confirm')).toHaveLength(1));
  expect((calls('product_percentage_batch_confirm')[0][1] as { payload: { product_ids: string[] } }).payload.product_ids).toEqual(expectedIds);
  expect(products.filter(row => row.price === 900).map(row => row.id)).toEqual(expectedIds);
  expect(products.filter(row => row.price === 1000)).toHaveLength(35);
}, 30000);

it('respeta el máximo de 1000 IDs al seleccionar resultados o marcar otro producto', async () => {
  products = Array.from({ length: 1001 }, (_, index) => ({ ...product, id: `item-${index}`, name: `Producto ${index}`, code: `P${index}`, category: index===1000?'Extra':'Lote' }));
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  const selectResults = section.querySelector<HTMLButtonElement>('.bulk-price-results button')!;
  const category = within(section).getByLabelText('Categoría para la subida');
  expect(selectResults).toBeDisabled();
  expect(within(section).getByText(/La selección completa supera el máximo de 1000/)).toBeInTheDocument();
  fireEvent.change(category, { target: { value: 'Lote' } });
  fireEvent.click(selectResults);
  expect(within(section).getByText('1000 seleccionados')).toBeInTheDocument();
  fireEvent.change(category, { target: { value: 'Extra' } });
  const lastProduct = section.querySelector<HTMLInputElement>('.bulk-price-products input[type="checkbox"]')!;
  expect(lastProduct).toBeDisabled();
  expect(selectResults).toBeDisabled();
  fireEvent.click(section.querySelector<HTMLButtonElement>('[aria-label="Quitar Producto 0"]')!);
  expect(lastProduct).toBeEnabled();
  fireEvent.click(lastProduct);
  expect(within(section).getByText('1000 seleccionados')).toBeInTheDocument();
}, 30000);

// Run explicitly with DOGGYAPP_PERF=1. jsdom measures React/DOM work with a
// mocked invoke; it cannot measure the native WebView or Tauri IPC transport.
it.skipIf(process.env.DOGGYAPP_PERF !== '1')('mide el dibujo sintético de 3000 productos', async () => {
  products = Array.from({ length: 3000 }, (_, index) => ({
    ...product, id: `perf-${index}`, name: `Producto ${String(index).padStart(4, '0')}`,
    code: `PERF-${index}`, supplier_id: index % 2 ? 'a' : null,
  }));
  suppliers = [{ id: 'a', name: 'Proveedor A' }];
  const start = performance.now();
  render(<App />);
  await screen.findByRole('button', { name: 'Productos' });
  const loaded = performance.now();
  fireEvent.click(screen.getByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  expect(section.querySelectorAll('input[type="checkbox"]')).toHaveLength(3000);
  expect(screen.getByRole('region', { name: 'Catálogo de productos' }).querySelectorAll('tbody tr')).toHaveLength(25);
  const drawn = performance.now();
  console.info(`synthetic_ui products=3000 load_ms=${(loaded-start).toFixed(2)} products_draw_ms=${(drawn-loaded).toFixed(2)}`);
}, 30000);

it('cancela e invalida la vista previa múltiple sin registrar cambios', async () => {
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  await actor.click(within(section).getByRole('checkbox', { name: /Alimento/ }));
  await actor.type(within(section).getByLabelText(/^Porcentaje de subida/), '10');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar subida a 1 producto' });
  await actor.selectOptions(within(section).getByLabelText('Importe a subir'), 'cash_price');
  expect(within(section).queryByRole('button', { name: 'Aplicar subida a 1 producto' })).not.toBeInTheDocument();
  batchPreviewError = 'El precio en efectivo no está configurado';
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  expect(await within(section).findByRole('alert')).toHaveTextContent(batchPreviewError);
  batchPreviewError = null;
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  await within(section).findByRole('button', { name: 'Aplicar subida a 1 producto' });
  confirmMock.mockResolvedValueOnce(false);
  await actor.click(within(section).getByRole('button', { name: 'Aplicar subida a 1 producto' }));
  expect(calls('product_percentage_batch_confirm')).toHaveLength(0);
  batchConfirmError = 'La vista previa ha caducado';
  await actor.click(within(section).getByRole('button', { name: 'Aplicar subida a 1 producto' }));
  expect(await screen.findByRole('alert')).toHaveTextContent(batchConfirmError);
  expect(products[0].cash_price).toBe(900);
});

it('ignora dos clics de confirmación mientras sigue pendiente la subida múltiple', async () => {
  let finish: (value: unknown) => void = () => undefined;
  const pending = new Promise<unknown>(resolve => { finish = resolve; });
  const base = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (command, args) => {
    if ((args as { kind: string }).kind === 'product_percentage_batch_confirm') return await pending as never;
    return base(command, args);
  });
  const actor = userEvent.setup();
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: 'Productos' }));
  const section = screen.getByRole('region', { name: 'Subida porcentual de varios productos' });
  await actor.click(within(section).getByRole('checkbox', { name: /Alimento/ }));
  await actor.type(within(section).getByLabelText(/^Porcentaje de subida/), '10');
  await actor.click(within(section).getByRole('button', { name: 'Ver vista previa' }));
  const button = await within(section).findByRole('button', { name: 'Aplicar subida a 1 producto' });
  fireEvent.click(button);
  fireEvent.click(button);
  await waitFor(() => expect(calls('product_percentage_batch_confirm')).toHaveLength(1));
  finish({ items: [{ product_id: 'food', new_cents: 1100 }] });
  await waitFor(() => expect(within(section).getByText('0 seleccionados')).toBeInTheDocument());
  expect(calls('product_percentage_batch_confirm')).toHaveLength(1);
});
