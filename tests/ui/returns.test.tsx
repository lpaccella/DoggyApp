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

function employeeHistory(onReturn: (payload: Record<string, unknown>) => Promise<unknown>) {
  let returned = 0;
  let historyReads = 0;
  const sent: Record<string, unknown>[] = [];
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never;
    if (kind === 'snapshot') return {
      products: [{ id: 'product-1', name: 'Alimento', code: 'FOOD', barcode: '', category: 'Comida', price: 1000, cash_price: 900, unit: 'unidad', stock: 1000 + returned, active: 1 }],
      suppliers: [], config: { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 },
      active_shift: { business_date: '2026-09-24', shift: 'manana', opened_at: '2026-09-24 08:00:00' },
    } as never;
    if (kind === 'sales_history') {
      historyReads++;
      return { sales: [{ id: 'sale-001', created_at: '2026-09-24 09:00:00', total: 1800, payment: 'efectivo' }], sale_lines: [
        { id: 'line-1', sale_id: 'sale-001', product_id: 'product-1', description: 'Alimento', code: 'FOOD', price: 900, quantity: 2000, total: 1800, returned },
      ], total: 1 } as never;
    }
    if (kind === 'return') {
      sent.push(payload);
      const result = await onReturn(payload);
      returned = 1000;
      return result as never;
    }
    throw new Error(`Unexpected operation: ${kind}`);
  });
  return { sent, get historyReads() { return historyReads; } };
}

async function prepareReturn(user: ReturnType<typeof userEvent.setup>) {
  render(<App />);
  await user.click(await screen.findByRole('button', { name: 'Ventas' }));
  await user.click(await screen.findByRole('button', { name: 'Ver / devolver' }));
  await user.type(screen.getByLabelText('Devolver Alimento'), '1');
  await user.type(screen.getByLabelText('Motivo de devolución'), 'Bolsa dañada');
}

describe('devoluciones de Empleado', () => {
  beforeEach(() => { invokeMock.mockReset(); confirmMock.mockReset(); });
  afterEach(() => cleanup());

  it('conserva el formulario y no llama a Rust al cancelar la confirmación', async () => {
    const backend = employeeHistory(async () => ({ id: 'unexpected', total: 900 }));
    confirmMock.mockResolvedValue(false as never);
    const user = userEvent.setup();
    await prepareReturn(user);
    await user.click(screen.getByRole('button', { name: 'Registrar devolución' }));
    await waitFor(() => expect(confirmMock).toHaveBeenCalledOnce());
    expect(confirmMock.mock.calls[0][0]).toContain('Se registrará la devolución en DoggyApp');
    expect(confirmMock.mock.calls[0][0]).not.toMatch(/reembolso externo|reembolso completado/i);
    expect(backend.sent).toHaveLength(0);
    expect(screen.getByLabelText('Devolver Alimento')).toHaveValue('1');
    expect(screen.getByLabelText('Motivo de devolución')).toHaveValue('Bolsa dañada');
  });

  it('registra la devolución, limpia el formulario y recarga las cantidades del historial', async () => {
    const backend = employeeHistory(async () => ({ id: 'return-1', total: 900 }));
    confirmMock.mockResolvedValue(true as never);
    const user = userEvent.setup();
    await prepareReturn(user);
    await user.click(screen.getByRole('button', { name: 'Registrar devolución' }));
    await waitFor(() => expect(backend.historyReads).toBeGreaterThanOrEqual(2));
    expect(backend.sent).toEqual([{ sale_id: 'sale-001', reason: 'Bolsa dañada', lines: [{ line_id: 'line-1', quantity: '1' }], request_key: expect.any(String) }]);
    const detail = screen.getByRole('heading', { name: 'Venta sale-001' }).closest('section')!;
    await waitFor(() => expect(within(within(detail).getByRole('row', { name: /Alimento/ })).getAllByRole('cell')[3]).toHaveTextContent('1'));
    expect(await screen.findByText('Devolución parcial')).toBeInTheDocument();
    expect(screen.getByLabelText('Devolver Alimento')).toHaveValue('');
    expect(screen.getByLabelText('Motivo de devolución')).toHaveValue('');
    expect(screen.getByText('Devolución registrada. Las existencias están actualizadas.')).toBeInTheDocument();
  });

  it('muestra el error, conserva las cantidades y permite reintentar con la misma clave', async () => {
    let attempts = 0;
    const backend = employeeHistory(async () => {
      if (++attempts === 1) throw new Error('No se pudo registrar la devolución');
      return { id: 'return-retry', total: 900 };
    });
    confirmMock.mockResolvedValue(true as never);
    const user = userEvent.setup();
    await prepareReturn(user);
    await user.click(screen.getByRole('button', { name: 'Registrar devolución' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo registrar la devolución');
    expect(screen.getByLabelText('Devolver Alimento')).toHaveValue('1');
    expect(screen.getByLabelText('Motivo de devolución')).toHaveValue('Bolsa dañada');
    expect(backend.historyReads).toBe(1);
    await user.click(screen.getByRole('button', { name: 'Registrar devolución' }));
    await waitFor(() => expect(backend.historyReads).toBeGreaterThanOrEqual(2));
    expect(backend.sent).toHaveLength(2);
    expect(backend.sent[1]).toEqual(backend.sent[0]);
  });
});
