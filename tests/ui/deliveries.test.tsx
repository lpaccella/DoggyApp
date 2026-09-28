import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const confirmMock = vi.mocked(confirm);
const product = { id: 'food-1', name: 'Alimento', code: 'FOOD', barcode: '', category: 'Comida', price: 1200, cash_price: 1000, special_price: 850, unit: 'unidad', stock: 3000, active: 1 };
const employee = { id: 'employee-1', username: 'luis', role: 'Empleado' };
const admin = { id: 'admin-1', username: 'owner', role: 'Admin' };

function mockWorkspace(role: 'Admin' | 'Empleado', create: (payload: Record<string, unknown>) => Promise<unknown>, currentStock: () => number = () => product.stock) {
  const user = role === 'Admin' ? admin : employee;
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') return (role === 'Admin' ? {
      products: [{ ...product, stock: currentStock() }], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [],
      movements: [], suppliers: [], imports: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 },
      backup_destination: null, last_backup: null, backup_error: null, attachments: [], inventory_capital: '0',
    } : {
      products: [{ ...product, stock: currentStock(), special_price: undefined }], quick_product_ids: [], suppliers: [],
      config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 }, active_shift: null,
    }) as never;
    if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
    if (kind === 'delivery_create') return await create(payload) as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
}

function mockDeliveryList(role: 'Admin' | 'Empleado', list: (payload: Record<string, unknown>) => Promise<unknown>, mark?: (payload: Record<string, unknown>) => Promise<unknown>, pay?: (payload: Record<string, unknown>) => Promise<unknown>, cancel?: (payload: Record<string, unknown>) => Promise<unknown>, currentStock?: () => number) {
  mockWorkspace(role, async () => { throw new Error('Unexpected delivery creation'); }, currentStock);
  const base = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'delivery_list') return await list(payload) as never;
    if (kind === 'delivery_mark_done' && mark) return await mark(payload) as never;
    if (kind === 'delivery_confirm_payment' && pay) return await pay(payload) as never;
    if (kind === 'delivery_cancel' && cancel) return await cancel(payload) as never;
    return base(command, args);
  });
}

const listedDelivery = {
  id: 'delivery-1', customer_name: 'Ada', customer_surname: 'Ejemplo', customer_address: 'Calle Uno',
  customer_phone: '600000000', delivery_date: '2026-09-26', delivery_slot: 'Tarde', payment_method: 'transferencia',
  delivery_status: 'pendiente', payment_status: 'pendiente', total: 2400, created_at: '2026-09-25 10:00:00',
  created_by: 'owner', lines: [{ id: 'line-1', description: 'Alimento', code: 'FOOD', unit: 'unidad',
    price: 1200, quantity: 2000, total: 2400, cost: 700 }],
};

async function openDelivery(actor: ReturnType<typeof userEvent.setup>, role: 'Admin' | 'Empleado' = 'Empleado') {
  render(<App />);
  await actor.click(await screen.findByRole('button', { name: /Ventas/ }));
  await actor.click(await screen.findByRole('button', { name: 'Venta con envío' }));
  await actor.click(screen.getByRole('button', { name: /Alimento.*FOOD/ }));
}

async function fillContact(actor: ReturnType<typeof userEvent.setup>) {
  await actor.type(screen.getByLabelText('Nombre'), 'Ada');
  await actor.type(screen.getByLabelText('Apellido'), 'Ejemplo');
  await actor.type(screen.getByLabelText('Dirección de entrega'), 'Calle Uno');
  await actor.type(screen.getByLabelText('Teléfono'), '600000000');
  fireEvent.change(screen.getByLabelText('Fecha de entrega'), { target: { value: '2026-09-26' } });
  await actor.type(screen.getByLabelText('Franja de entrega'), 'Tarde');
}

describe('venta con envío', () => {
  beforeEach(() => { invokeMock.mockReset(); });
  afterEach(() => cleanup());

  it('exige los seis datos de entrega antes de enviar', async () => {
    mockWorkspace('Empleado', async () => ({ id: 'unexpected', total: 1000 }));
    const actor = userEvent.setup();
    await openDelivery(actor);
    const button = screen.getByRole('button', { name: 'Guardar venta con envío' });
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo nombre');
    expect(invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'delivery_create')).toHaveLength(0);
    for (const label of ['Nombre', 'Apellido', 'Dirección de entrega', 'Teléfono', 'Fecha de entrega', 'Franja de entrega']) {
      expect(screen.getByLabelText(label)).toBeRequired();
    }
    await actor.type(screen.getByLabelText('Nombre'), 'Ada');
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo apellido');
    await actor.type(screen.getByLabelText('Apellido'), 'Ejemplo');
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo dirección');
    await actor.type(screen.getByLabelText('Dirección de entrega'), 'Calle Uno');
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo teléfono');
    await actor.type(screen.getByLabelText('Teléfono'), '600000000');
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo fecha de entrega');
    fireEvent.change(screen.getByLabelText('Fecha de entrega'), { target: { value: '2026-09-26' } });
    await actor.click(button);
    expect(screen.getByRole('alert')).toHaveTextContent('Completa el campo franja de entrega');
    expect(invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'delivery_create')).toHaveLength(0);
  });

  it('muestra el total y envía una sola creación sin caja abierta ni cobro', async () => {
    const sent: Record<string, unknown>[] = [];
    mockWorkspace('Empleado', async payload => { sent.push(payload); return { id: 'delivery-1234', total: 2400 }; });
    const actor = userEvent.setup();
    await openDelivery(actor);
    expect(screen.queryByRole('button', { name: 'Confirmar venta' })).not.toBeInTheDocument();
    await actor.click(screen.getByRole('button', { name: 'Venta normal' }));
    expect(screen.getByRole('button', { name: 'Confirmar venta' })).toBeDisabled();
    expect(screen.queryByRole('heading', { name: 'Datos de entrega' })).not.toBeInTheDocument();
    await actor.click(screen.getByRole('button', { name: 'Venta con envío' }));
    expect(screen.queryByLabelText('Modalidad de precio para Alimento')).not.toBeInTheDocument();
    await actor.selectOptions(screen.getByLabelText('Forma de pago'), 'transferencia');
    await actor.clear(screen.getByLabelText('Cantidad de Alimento'));
    await actor.type(screen.getByLabelText('Cantidad de Alimento'), '2');
    const total = screen.getByText('Total previsto').closest('.sale-total')!;
    expect(within(total).getByText('24,00 EUR')).toBeInTheDocument();
    await fillContact(actor);
    await actor.click(screen.getByRole('button', { name: 'Guardar venta con envío' }));
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]).toEqual({
      customer_name: 'Ada', customer_surname: 'Ejemplo', customer_address: 'Calle Uno', customer_phone: '600000000',
      delivery_date: '2026-09-26', delivery_slot: 'Tarde', payment_method: 'transferencia',
      lines: [{ product_id: 'food-1', quantity: '2', price_mode: 'venta' }], request_key: expect.any(String),
    });
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'sale')).toBe(false);
    expect(await screen.findByText(/Envío delivery creado\. Pago pendiente\./)).toBeInTheDocument();
    expect(screen.getByText(/no se registró una venta ni un ingreso/)).toBeInTheDocument();
  });

  it('mantiene los datos y muestra el error del backend para poder reintentar', async () => {
    const sent: Record<string, unknown>[] = [];
    mockWorkspace('Empleado', async payload => { sent.push(payload); throw new Error('Existencias insuficientes'); });
    const actor = userEvent.setup();
    await openDelivery(actor);
    await fillContact(actor);
    await actor.click(screen.getByRole('button', { name: 'Guardar venta con envío' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Existencias insuficientes');
    expect(screen.getByLabelText('Dirección de entrega')).toHaveValue('Calle Uno');
    expect(screen.getByLabelText('Cantidad de Alimento')).toHaveValue('1');
    expect(sent).toHaveLength(1);
  });

  it('bloquea el doble envío mientras la solicitud está pendiente', async () => {
    let finish: (value: unknown) => void = () => undefined;
    const pending = new Promise<unknown>(resolve => { finish = resolve; });
    const sent: Record<string, unknown>[] = [];
    mockWorkspace('Empleado', async payload => { sent.push(payload); return pending; });
    const actor = userEvent.setup();
    await openDelivery(actor);
    await fillContact(actor);
    const form = screen.getByRole('button', { name: 'Guardar venta con envío' }).closest('form')!;
    fireEvent.submit(form);
    fireEvent.submit(form);
    expect(sent).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Guardando envío…' })).toBeDisabled();
    finish({ id: 'delivery-2', total: 1000 });
    expect(await screen.findByText(/Envío delivery creado\. Pago pendiente\./)).toBeInTheDocument();
    expect(sent).toHaveLength(1);
  });

  it('permite a Admin elegir el precio especial para el envío', async () => {
    const sent: Record<string, unknown>[] = [];
    mockWorkspace('Admin', async payload => { sent.push(payload); return { id: 'delivery-admin', total: 850 }; });
    const actor = userEvent.setup();
    await openDelivery(actor, 'Admin');
    await actor.selectOptions(screen.getByLabelText('Forma de pago'), 'transferencia');
    await actor.selectOptions(screen.getByLabelText('Modalidad de precio para Alimento'), 'especial');
    expect(within(screen.getByText('Total previsto').closest('.sale-total')!).getByText('8,50 EUR')).toBeInTheDocument();
    await fillContact(actor);
    await actor.click(screen.getByRole('button', { name: 'Guardar venta con envío' }));
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0].lines).toEqual([{ product_id: 'food-1', quantity: '1', price_mode: 'especial' }]);
  });
});

describe('lista de envíos', () => {
  beforeEach(() => { invokeMock.mockReset(); confirmMock.mockReset(); });
  afterEach(() => cleanup());

  for (const role of ['Admin', 'Empleado'] as const) {
    it(`permite a ${role} consultar el listado y detalle sin mostrar costes`, async () => {
      const requests: Record<string, unknown>[] = [];
      mockDeliveryList(role, async payload => { requests.push(payload); return { deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }; });
      const actor = userEvent.setup();
      render(<App />);
      await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
      expect(await screen.findByText('Ada Ejemplo')).toBeInTheDocument();
      expect(requests).toEqual([{ page: 0, page_size: 20 }]);
      await actor.click(screen.getByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
      const detail = screen.getByRole('region', { name: 'Detalle del envío' });
      expect(within(detail).getByText('600000000')).toBeInTheDocument();
      expect(within(detail).getByText('Calle Uno')).toBeInTheDocument();
      expect(within(detail).getByText('2026-09-26 · Tarde')).toBeInTheDocument();
      expect(within(detail).getByText('Transferencia')).toBeInTheDocument();
      expect(within(detail).getAllByText('Pendiente')).toHaveLength(2);
      expect(within(detail).getByText('Alimento')).toBeInTheDocument();
      expect(within(detail).getByText('2 unidad')).toBeInTheDocument();
      expect(within(detail).getAllByText('24,00 EUR')).toHaveLength(2);
      expect(within(detail).queryByText(/coste/i)).not.toBeInTheDocument();
      expect(within(detail).queryByText('7,00 EUR')).not.toBeInTheDocument();
      expect(within(detail).getByRole('button', { name: 'Marcar realizado' })).toBeInTheDocument();
      expect(within(detail).getByRole('button', { name: 'Confirmar cobro' })).toBeInTheDocument();
      expect(within(detail).getByRole('button', { name: 'Cancelar envío' })).toBeInTheDocument();
    });
  }

  it('envía filtros y pagina; al cambiar un filtro vuelve a la primera página', async () => {
    const requests: Record<string, unknown>[] = [];
    mockDeliveryList('Empleado', async payload => { requests.push(payload); return { deliveries: [listedDelivery], total: 25, page: payload.page, page_size: 20 }; });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await screen.findByText('Página 1 de 2 · 25 envíos');
    await actor.selectOptions(screen.getByLabelText('Estado de entrega'), 'pendiente');
    await actor.selectOptions(screen.getByLabelText('Estado de cobro'), 'cobrado');
    fireEvent.change(screen.getByLabelText('Entrega desde'), { target: { value: '2026-09-01' } });
    fireEvent.change(screen.getByLabelText('Entrega hasta'), { target: { value: '2026-09-30' } });
    await waitFor(() => expect(requests.at(-1)).toEqual({ page: 0, page_size: 20, delivery_status: 'pendiente', payment_status: 'cobrado', from_date: '2026-09-01', to_date: '2026-09-30' }));
    await actor.click(screen.getByRole('button', { name: 'Siguiente' }));
    expect(await screen.findByText('Página 2 de 2 · 25 envíos')).toBeInTheDocument();
    expect(requests.at(-1)?.page).toBe(1);
    await actor.selectOptions(screen.getByLabelText('Estado de entrega'), 'entregado');
    await waitFor(() => expect(requests.at(-1)).toMatchObject({ page: 0, delivery_status: 'entregado' }));
    expect(await screen.findByText('Página 1 de 2 · 25 envíos')).toBeInTheDocument();
  });

  it('muestra vacío y permite quitar filtros', async () => {
    mockDeliveryList('Admin', async () => ({ deliveries: [], total: 0, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    expect(await screen.findByText('No hay envíos para estos filtros.')).toBeInTheDocument();
    await actor.selectOptions(screen.getByLabelText('Estado de entrega'), 'cancelado');
    await actor.click(screen.getByRole('button', { name: 'Quitar filtros' }));
    expect(screen.getByLabelText('Estado de entrega')).toHaveValue('');
  });

  it('muestra error y permite reintentar', async () => {
    let attempts = 0;
    mockDeliveryList('Empleado', async () => { if (++attempts === 1) throw new Error('Sin conexión local'); return { deliveries: [], total: 0, page: 0, page_size: 20 }; });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Sin conexión local');
    await actor.click(screen.getByRole('button', { name: 'Reintentar' }));
    expect(await screen.findByText('No hay envíos para estos filtros.')).toBeInTheDocument();
    expect(attempts).toBe(2);
  });

  it('oculta la cancelación en envíos entregados, cancelados o cobrados', async () => {
    const delivered = { ...listedDelivery, id: 'delivery-done', delivery_status: 'entregado' };
    const cancelled = { ...listedDelivery, id: 'delivery-cancelled', customer_name: 'Eva', delivery_status: 'cancelado' };
    const paid = { ...listedDelivery, id: 'delivery-paid', customer_name: 'Lia', payment_status: 'cobrado' };
    mockDeliveryList('Empleado', async () => ({ deliveries: [delivered, cancelled, paid], total: 3, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Marcar realizado' })).not.toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Cancelar envío' })).not.toBeInTheDocument();
    await actor.click(screen.getByRole('button', { name: 'Ver envío de Eva Ejemplo' }));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Marcar realizado' })).not.toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Cancelar envío' })).not.toBeInTheDocument();
    await actor.click(screen.getByRole('button', { name: 'Ver envío de Lia Ejemplo' }));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Cancelar envío' })).not.toBeInTheDocument();
  });

  for (const role of ['Admin', 'Empleado'] as const) {
    it(`confirma y actualiza la entrega para ${role} sin cambiar el cobro`, async () => {
      confirmMock.mockResolvedValue(true);
      let row = { ...listedDelivery, payment_status: role === 'Admin' ? 'pendiente' : 'cobrado' };
      const requests: Record<string, unknown>[] = [];
      mockDeliveryList(role, async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), async payload => {
        requests.push(payload);
        row = { ...row, delivery_status: 'entregado' };
        return { id: row.id, delivery_status: 'entregado', delivered_at: '2026-09-26 18:00:00', delivered_by_user_id: role === 'Admin' ? admin.id : employee.id };
      });
      const actor = userEvent.setup();
      render(<App />);
      await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
      await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
      await actor.click(screen.getByRole('button', { name: 'Marcar realizado' }));
      await waitFor(() => expect(requests).toHaveLength(1));
      expect(confirmMock).toHaveBeenCalledWith(expect.stringContaining('El cobro seguirá en su estado actual'), expect.objectContaining({ title: 'Marcar envío realizado' }));
      expect(requests[0]).toEqual({ delivery_id: row.id, request_key: expect.any(String) });
      const detail = await screen.findByRole('region', { name: 'Detalle del envío' });
      await waitFor(() => expect(within(detail).getByText('Entregado')).toBeInTheDocument());
      expect(within(detail).getByText(role === 'Admin' ? 'Pendiente' : 'Cobrado')).toBeInTheDocument();
      expect(within(detail).queryByRole('button', { name: 'Marcar realizado' })).not.toBeInTheDocument();
      expect(screen.getByRole('status')).toHaveTextContent('El estado de cobro no cambió');
      expect(invokeMock.mock.calls.some(([, args]) => ['sale', 'cash_open', 'cash_move', 'cash_close'].includes((args as { kind: string }).kind))).toBe(false);
    });
  }

  it('pide confirmación y no llama al backend si se cancela', async () => {
    confirmMock.mockResolvedValue(false);
    mockDeliveryList('Empleado', async () => ({ deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Marcar realizado' }));
    expect(confirmMock).toHaveBeenCalledTimes(1);
    expect(invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'delivery_mark_done')).toHaveLength(0);
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
  });

  it('muestra el error y conserva la clave para reintentar', async () => {
    confirmMock.mockResolvedValue(true);
    const requests: Record<string, unknown>[] = [];
    let row = listedDelivery;
    mockDeliveryList('Empleado', async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), async payload => {
      requests.push(payload);
      if (requests.length === 1) throw new Error('Error al guardar');
      row = { ...row, delivery_status: 'entregado' };
      return { id: row.id, delivery_status: 'entregado', delivered_at: '2026-09-26 18:00:00', delivered_by_user_id: employee.id };
    });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Marcar realizado' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Error al guardar');
    expect(screen.getByRole('button', { name: 'Marcar realizado' })).toBeEnabled();
    await actor.click(screen.getByRole('button', { name: 'Marcar realizado' }));
    await waitFor(() => expect(requests).toHaveLength(2));
    expect(requests[1].request_key).toBe(requests[0].request_key);
    expect(await screen.findByText('Envío marcado como realizado. El estado de cobro no cambió.')).toBeInTheDocument();
  });

  it('bloquea el doble clic mientras la operación está pendiente', async () => {
    confirmMock.mockResolvedValue(true);
    let finish: (value: unknown) => void = () => undefined;
    const pending = new Promise<unknown>(resolve => { finish = resolve; });
    const requests: Record<string, unknown>[] = [];
    let row = listedDelivery;
    mockDeliveryList('Admin', async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), async payload => {
      requests.push(payload);
      const result = await pending;
      row = { ...row, delivery_status: 'entregado' };
      return result;
    });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    const button = screen.getByRole('button', { name: 'Marcar realizado' });
    fireEvent.click(button);
    fireEvent.click(button);
    await waitFor(() => expect(requests).toHaveLength(1));
    expect(screen.getAllByRole('button', { name: 'Procesando…' })).toHaveLength(2);
    for (const action of screen.getAllByRole('button', { name: 'Procesando…' })) expect(action).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Cancelar envío' })).toBeDisabled();
    finish({ id: row.id, delivery_status: 'entregado', delivered_at: '2026-09-26 18:00:00', delivered_by_user_id: admin.id });
    expect(await screen.findByText('Envío marcado como realizado. El estado de cobro no cambió.')).toBeInTheDocument();
    expect(requests).toHaveLength(1);
  });

  for (const role of ['Admin', 'Empleado'] as const) {
    it(`confirma el cobro para ${role} con el importe y método originales`, async () => {
      confirmMock.mockResolvedValue(true);
      let row = listedDelivery;
      const requests: Record<string, unknown>[] = [];
      mockDeliveryList(role, async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), undefined, async payload => {
        requests.push(payload);
        row = { ...row, payment_status: 'cobrado' };
        return { delivery_id: row.id, payment_status: 'cobrado', total: row.total, sale_id: 'sale-1' };
      });
      const actor = userEvent.setup();
      render(<App />);
      await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
      await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
      await actor.click(screen.getByRole('button', { name: 'Confirmar cobro' }));
      await waitFor(() => expect(requests).toHaveLength(1));
      expect(confirmMock).toHaveBeenCalledWith(expect.stringContaining('24,00 EUR por Transferencia'), expect.objectContaining({ title: 'Confirmar cobro del envío' }));
      expect(requests[0]).toEqual({ delivery_id: row.id, request_key: expect.any(String) });
      const detail = screen.getByRole('region', { name: 'Detalle del envío' });
      await waitFor(() => expect(within(detail).getByText('Cobrado')).toBeInTheDocument());
      expect(within(detail).getByText('Transferencia')).toBeInTheDocument();
      expect(within(detail).queryByRole('button', { name: 'Confirmar cobro' })).not.toBeInTheDocument();
      expect(screen.getByRole('status')).toHaveTextContent('Cobro confirmado');
      expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'sale')).toBe(false);
    });
  }

  it('no envía el cobro si se cancela el diálogo', async () => {
    confirmMock.mockResolvedValue(false);
    mockDeliveryList('Empleado', async () => ({ deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Confirmar cobro' }));
    expect(confirmMock).toHaveBeenCalledTimes(1);
    expect(invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'delivery_confirm_payment')).toHaveLength(0);
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
  });

  it('muestra el error de caja cerrada y permite reintentar con la misma clave', async () => {
    confirmMock.mockResolvedValue(true);
    let row = listedDelivery;
    const requests: Record<string, unknown>[] = [];
    mockDeliveryList('Empleado', async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), undefined, async payload => {
      requests.push(payload);
      if (requests.length === 1) throw new Error('Abre la caja antes de registrar esta operación');
      row = { ...row, payment_status: 'cobrado' };
      return { delivery_id: row.id, payment_status: 'cobrado', total: row.total, sale_id: 'sale-1' };
    });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Confirmar cobro' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Abre la caja antes de registrar esta operación');
    const detail = screen.getByRole('region', { name: 'Detalle del envío' });
    expect(within(detail).getAllByText('Pendiente')).toHaveLength(2);
    expect(within(detail).getByRole('button', { name: 'Confirmar cobro' })).toBeEnabled();
    await actor.click(screen.getByRole('button', { name: 'Confirmar cobro' }));
    await waitFor(() => expect(requests).toHaveLength(2));
    expect(requests[1].request_key).toBe(requests[0].request_key);
    expect(await screen.findByText('Cobro confirmado.')).toBeInTheDocument();
  });

  it('oculta el cobro en envíos cobrados o cancelados', async () => {
    const paid = { ...listedDelivery, payment_status: 'cobrado' };
    const cancelled = { ...listedDelivery, id: 'delivery-cancelled', customer_name: 'Eva', delivery_status: 'cancelado' };
    mockDeliveryList('Admin', async () => ({ deliveries: [paid, cancelled], total: 2, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Confirmar cobro' })).not.toBeInTheDocument();
    await actor.click(screen.getByRole('button', { name: 'Ver envío de Eva Ejemplo' }));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).queryByRole('button', { name: 'Confirmar cobro' })).not.toBeInTheDocument();
  });

  it('bloquea el doble clic y conserva Pendiente hasta recibir la respuesta del backend', async () => {
    confirmMock.mockResolvedValue(true);
    let finish: (value: unknown) => void = () => undefined;
    const pending = new Promise<unknown>(resolve => { finish = resolve; });
    const requests: Record<string, unknown>[] = [];
    let row = listedDelivery;
    mockDeliveryList('Admin', async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), undefined, async payload => {
      requests.push(payload);
      const response = await pending;
      row = { ...row, payment_status: 'cobrado' };
      return response;
    });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    const button = screen.getByRole('button', { name: 'Confirmar cobro' });
    fireEvent.click(button);
    fireEvent.click(button);
    await waitFor(() => expect(requests).toHaveLength(1));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
    expect(screen.getAllByRole('button', { name: 'Procesando…' }).every(item => item.hasAttribute('disabled'))).toBe(true);
    finish({ delivery_id: row.id, payment_status: 'cobrado', total: row.total, sale_id: 'sale-1' });
    expect(await screen.findByText('Cobro confirmado.')).toBeInTheDocument();
    expect(requests).toHaveLength(1);
  });

  it('exige un motivo antes de pedir confirmación o llamar al backend', async () => {
    mockDeliveryList('Empleado', async () => ({ deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Cancelar envío' }));
    const form = screen.getByRole('form', { name: 'Motivo para cancelar el envío' });
    expect(within(form).getByLabelText('Motivo de cancelación')).toHaveValue('');
    await actor.click(within(form).getByRole('button', { name: 'Confirmar cancelación' }));
    expect(within(form).getByRole('alert')).toHaveTextContent('Indica el motivo');
    await actor.type(within(form).getByLabelText('Motivo de cancelación'), '   ');
    await actor.click(within(form).getByRole('button', { name: 'Confirmar cancelación' }));
    expect(within(form).getByRole('alert')).toHaveTextContent('Indica el motivo');
    expect(confirmMock).not.toHaveBeenCalled();
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'delivery_cancel')).toBe(false);
  });

  it('conserva Pendiente y el motivo si se cancela el diálogo de confirmación', async () => {
    confirmMock.mockResolvedValue(false);
    mockDeliveryList('Admin', async () => ({ deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }));
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Cancelar envío' }));
    await actor.type(screen.getByLabelText('Motivo de cancelación'), 'Cliente desistió');
    await actor.click(screen.getByRole('button', { name: 'Confirmar cancelación' }));
    expect(confirmMock).toHaveBeenCalledWith(expect.stringContaining('Cliente desistió'), expect.objectContaining({ title: 'Cancelar envío' }));
    expect(invokeMock.mock.calls.some(([, args]) => (args as { kind: string }).kind === 'delivery_cancel')).toBe(false);
    expect(screen.getByLabelText('Motivo de cancelación')).toHaveValue('Cliente desistió');
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
  });

  for (const role of ['Admin', 'Empleado'] as const) {
    it(`cancela para ${role} y refresca el stock y el estado tras la respuesta`, async () => {
      confirmMock.mockResolvedValue(true);
      let currentStock = 3000;
      let row: typeof listedDelivery & {cancel_reason?: string;cancelled_at?: string;cancelled_by?: string} = listedDelivery;
      const requests: Record<string, unknown>[] = [];
      mockDeliveryList(role, async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), undefined, undefined, async payload => {
        requests.push(payload);
        currentStock = 5000;
        row = { ...row, delivery_status: 'cancelado', cancel_reason: 'Cliente desistió', cancelled_at: '2026-09-25 12:00:00', cancelled_by: role === 'Admin' ? 'owner' : 'luis' };
        return { id: row.id, delivery_status: 'cancelado', cancel_reason: 'Cliente desistió', cancelled_at: row.cancelled_at, cancelled_by_user_id: role === 'Admin' ? admin.id : employee.id };
      }, () => currentStock);
      const actor = userEvent.setup();
      render(<App />);
      await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
      await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
      await actor.click(screen.getByRole('button', { name: 'Cancelar envío' }));
      await actor.type(screen.getByLabelText('Motivo de cancelación'), '  Cliente desistió  ');
      await actor.click(screen.getByRole('button', { name: 'Confirmar cancelación' }));
      await waitFor(() => expect(requests).toHaveLength(1));
      expect(requests[0]).toEqual({ delivery_id: row.id, request_key: expect.any(String), reason: 'Cliente desistió' });
      const detail = screen.getByRole('region', { name: 'Detalle del envío' });
      await waitFor(() => expect(within(detail).getByText('Cancelado')).toBeInTheDocument());
      expect(within(detail).getByText('Cliente desistió')).toBeInTheDocument();
      expect(within(detail).queryByRole('button', { name: 'Cancelar envío' })).not.toBeInTheDocument();
      expect(screen.getByRole('status')).toHaveTextContent('Las existencias se repusieron');
      expect(invokeMock.mock.calls.filter(([, args]) => (args as { kind: string }).kind === 'snapshot').length).toBeGreaterThan(1);
      await actor.click(screen.getByRole('button', { name: 'Productos' }));
      expect(await screen.findByText('5 unidad')).toBeInTheDocument();
    });
  }

  it('muestra un error sin cambiar el estado ni el stock y reintenta con la misma clave', async () => {
    confirmMock.mockResolvedValue(true);
    let currentStock = 3000;
    let row = listedDelivery;
    const requests: Record<string, unknown>[] = [];
    mockDeliveryList('Empleado', async () => ({ deliveries: [row], total: 1, page: 0, page_size: 20 }), undefined, undefined, async payload => {
      requests.push(payload);
      if (requests.length === 1) throw new Error('No se pudo cancelar');
      currentStock = 5000;
      row = { ...row, delivery_status: 'cancelado' };
      return { id: row.id, delivery_status: 'cancelado', cancel_reason: 'Cliente desistió', cancelled_at: '2026-09-25 12:00:00', cancelled_by_user_id: employee.id };
    }, () => currentStock);
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Cancelar envío' }));
    await actor.type(screen.getByLabelText('Motivo de cancelación'), 'Cliente desistió');
    await actor.click(screen.getByRole('button', { name: 'Confirmar cancelación' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo cancelar');
    expect(screen.getByLabelText('Motivo de cancelación')).toHaveValue('Cliente desistió');
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
    expect(currentStock).toBe(3000);
    await actor.click(screen.getByRole('button', { name: 'Confirmar cancelación' }));
    await waitFor(() => expect(requests).toHaveLength(2));
    expect(requests[1].request_key).toBe(requests[0].request_key);
    expect(await screen.findByText('Envío cancelado. Las existencias se repusieron.')).toBeInTheDocument();
  });

  it('bloquea el doble envío de la cancelación mientras espera al backend', async () => {
    confirmMock.mockResolvedValue(true);
    let finish: (value: unknown) => void = () => undefined;
    const pending = new Promise<unknown>(resolve => { finish = resolve; });
    const requests: Record<string, unknown>[] = [];
    mockDeliveryList('Admin', async () => ({ deliveries: [listedDelivery], total: 1, page: 0, page_size: 20 }), undefined, undefined, async payload => { requests.push(payload); return await pending; });
    const actor = userEvent.setup();
    render(<App />);
    await actor.click(await screen.findByRole('button', { name: 'Envíos' }));
    await actor.click(await screen.findByRole('button', { name: 'Ver envío de Ada Ejemplo' }));
    await actor.click(screen.getByRole('button', { name: 'Cancelar envío' }));
    await actor.type(screen.getByLabelText('Motivo de cancelación'), 'Cliente desistió');
    const button = screen.getByRole('button', { name: 'Confirmar cancelación' });
    fireEvent.click(button);
    fireEvent.click(button);
    await waitFor(() => expect(requests).toHaveLength(1));
    expect(within(screen.getByRole('region', { name: 'Detalle del envío' })).getAllByText('Pendiente')).toHaveLength(2);
    expect(screen.getAllByRole('button', { name: 'Procesando…' }).every(item => item.hasAttribute('disabled'))).toBe(true);
    finish({ id: listedDelivery.id, delivery_status: 'cancelado', cancel_reason: 'Cliente desistió', cancelled_at: '2026-09-25 12:00:00', cancelled_by_user_id: admin.id });
    expect(await screen.findByText('Envío cancelado. Las existencias se repusieron.')).toBeInTheDocument();
    expect(requests).toHaveLength(1);
  });
});
