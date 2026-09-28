import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const confirmMock = vi.mocked(confirm);
const supplier = { id: 'supplier-1', name: 'Distribuidora Norte' };
const products = [
  { id: 'food-1', name: 'Alimento', code: 'FOOD', barcode: '', category: 'Comida', price: 1000, cash_price: 900, unit: 'unidad', stock: 1000, active: 1 },
  { id: 'sand-1', name: 'Arena', code: 'SAND', barcode: '', category: 'Higiene', price: 500, cash_price: 500, unit: 'kg', stock: 2000, active: 1 },
];

function mockEmployee(receive: (payload: Record<string, unknown>) => Promise<unknown>) {
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never;
    if (kind === 'snapshot') return { products, suppliers: [supplier], config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 }, active_shift: null } as never;
    if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
    if (kind === 'supplier_receive') return await receive(payload) as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
}

describe('recepciones de Empleado', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    confirmMock.mockReset().mockResolvedValue(true as never);
  });
  afterEach(() => cleanup());

  it('selecciona proveedor y productos, confirma y muestra el resultado sin enviar costes ni ajustes', async () => {
    const received: Record<string, unknown>[] = [];
    mockEmployee(async payload => { received.push(payload); return { id: 'receipt-1', lines: 2 }; });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Recepciones' }));
    expect(screen.getByRole('heading', { name: 'Nueva recepción de proveedor' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Inventario' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Proveedores' })).not.toBeInTheDocument();
    expect(screen.queryByText(/coste|ajuste manual/i)).not.toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('Proveedor'), supplier.id);
    await user.type(screen.getByLabelText('Referencia del proveedor (opcional)'), 'Albarán 42');
    await user.selectOptions(screen.getByLabelText('Producto'), 'food-1');
    await user.click(screen.getByRole('button', { name: 'Agregar producto' }));
    await user.selectOptions(screen.getByLabelText('Producto'), 'sand-1');
    await user.clear(screen.getByLabelText('Cantidad'));
    await user.type(screen.getByLabelText('Cantidad'), '1,250');
    await user.click(screen.getByRole('button', { name: 'Agregar producto' }));
    expect(screen.getByText('Productos a recibir')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Confirmar recepción' }));

    expect(await screen.findByText('Referencia interna: receipt-1')).toBeInTheDocument();
    expect(screen.getByText('Productos: 2')).toBeInTheDocument();
    expect(confirmMock).toHaveBeenCalledOnce();
    expect(received).toHaveLength(1);
    expect(received[0]).toEqual({ supplier_id: 'supplier-1', reference: 'Albarán 42', lines: [
      { product_id: 'food-1', quantity: '1' },
      { product_id: 'sand-1', quantity: '1,250' },
    ], request_key: expect.any(String) });
    expect(screen.getByLabelText('Proveedor')).toHaveValue('');
    expect(screen.getByLabelText('Referencia del proveedor (opcional)')).toHaveValue('');
    expect(screen.queryByText('Productos a recibir')).not.toBeInTheDocument();
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'stock_adjust')).toBe(false);
  });

  it('bloquea cantidades no positivas y fracciones de productos por unidad antes del envío', async () => {
    mockEmployee(async () => ({ id: 'receipt-1', lines: 1 }));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Recepciones' }));
    await user.selectOptions(screen.getByLabelText('Producto'), 'food-1');
    for (const amount of ['-1', '0', '0,500']) {
      await user.clear(screen.getByLabelText('Cantidad'));
      await user.type(screen.getByLabelText('Cantidad'), amount);
      await user.click(screen.getByRole('button', { name: 'Agregar producto' }));
      expect(screen.getByRole('alert')).toHaveTextContent('cantidad positiva válida');
    }
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'supplier_receive')).toBe(false);
    expect(screen.queryByText('Productos a recibir')).not.toBeInTheDocument();
  });

  it('mantiene la recepción preparada cuando se cancela la confirmación', async () => {
    confirmMock.mockResolvedValue(false as never);
    mockEmployee(async () => ({ id: 'unexpected', lines: 1 }));
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Recepciones' }));
    await user.selectOptions(screen.getByLabelText('Proveedor'), supplier.id);
    await user.selectOptions(screen.getByLabelText('Producto'), 'food-1');
    await user.click(screen.getByRole('button', { name: 'Agregar producto' }));
    await user.click(screen.getByRole('button', { name: 'Confirmar recepción' }));
    await waitFor(() => expect(confirmMock).toHaveBeenCalledOnce());
    expect(screen.getByLabelText('Proveedor')).toHaveValue(supplier.id);
    expect(screen.getByText('Productos a recibir')).toBeInTheDocument();
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'supplier_receive')).toBe(false);
  });

  it('muestra el rechazo, conserva el formulario y permite reintentar con la misma clave', async () => {
    const received: Record<string, unknown>[] = [];
    mockEmployee(async payload => {
      received.push(payload);
      if (received.length === 1) throw new Error('No se pudo registrar la recepción');
      return { id: 'receipt-retry', lines: 1 };
    });
    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Recepciones' }));
    await user.selectOptions(screen.getByLabelText('Proveedor'), supplier.id);
    await user.type(screen.getByLabelText('Referencia del proveedor (opcional)'), 'Reintento');
    await user.selectOptions(screen.getByLabelText('Producto'), 'food-1');
    await user.click(screen.getByRole('button', { name: 'Agregar producto' }));
    await user.click(screen.getByRole('button', { name: 'Confirmar recepción' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo registrar la recepción');
    expect(screen.getByLabelText('Proveedor')).toHaveValue(supplier.id);
    expect(screen.getByLabelText('Referencia del proveedor (opcional)')).toHaveValue('Reintento');
    expect(within(screen.getByText('Productos a recibir').parentElement!).getByText('Alimento')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Confirmar recepción' }));
    await waitFor(() => expect(screen.getByText('Referencia interna: receipt-retry')).toBeInTheDocument());
    expect(received).toHaveLength(2);
    expect(received[1]).toEqual(received[0]);
    expect(screen.getByLabelText('Proveedor')).toHaveValue('');
  });
});
