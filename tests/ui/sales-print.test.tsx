import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, expect, it, vi } from 'vitest';
import { SalesPrintView } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
const call = vi.mocked(invoke);
afterEach(() => { cleanup(); call.mockReset(); vi.restoreAllMocks(); });

async function selectRange(user: ReturnType<typeof userEvent.setup>) {
  await user.type(screen.getByLabelText('Desde'), '2026-09-25');
  await user.type(screen.getByLabelText('Hasta'), '2026-09-26');
}

it('imprime las 205 ventas consultadas, el rango y el estado de devolución', async () => {
  const user = userEvent.setup();
  const sales = Array.from({ length: 205 }, (_, index) => ({
    id: `venta-${String(index).padStart(3, '0')}`,
    created_at: index === 0 ? '2026-09-25 00:00:00' : '2026-09-26 23:59:59',
    payment: index === 0 ? 'efectivo' : 'tarjeta_debito',
    total: 12345,
  }));
  const sale_lines = sales.map(sale => ({ id: `linea-${sale.id}`, sale_id: sale.id, quantity: 2000, returned: sale.id === sales[0].id ? 1000 : 0 }));
  const returns = [
    { id: 'devolucion-1', sale_id: sales[0].id, status: 'active' },
    { id: 'devolucion-2', sale_id: sales[1].id, status: 'reversed' },
  ];
  const return_lines = returns.map(item => ({ id: `linea-${item.id}`, return_id: item.id, sale_line_id: `linea-${item.sale_id}`, quantity: 1000 }));
  call.mockResolvedValueOnce({ from_date: '2026-09-25', to_date: '2026-09-26', total: sales.length, total_lines: sale_lines.length, total_returns: returns.length, total_return_lines: return_lines.length, sales, sale_lines, returns, return_lines } as never);
  call.mockResolvedValueOnce(undefined as never);
  render(<SalesPrintView shopName="Tienda de prueba" currency="EUR" />);
  await selectRange(user);
  await user.click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  await waitFor(() => expect(call).toHaveBeenCalledTimes(2));
  expect(call).toHaveBeenNthCalledWith(1, 'action', { kind: 'sales_print_report', payload: { from_date: '2026-09-25', to_date: '2026-09-26' } });
  expect(call).toHaveBeenNthCalledWith(2, 'print_report');
  const report = screen.getByRole('article', { name: 'Reporte de ventas por fechas' });
  expect(within(report).getByText('Ventas · registro interno')).toBeInTheDocument();
  expect(within(report).getByText(/Desde 2026-09-25 hasta 2026-09-26/)).toBeInTheDocument();
  expect(screen.getByText('205 ventas incluidas', { selector: '.print-count' })).toBeInTheDocument();
  expect(within(report).getAllByRole('row')).toHaveLength(206);
  expect(within(report).getByText('venta-204')).toBeInTheDocument();
  expect(within(report).getByText('2026-09-25 00:00:00')).toBeInTheDocument();
  expect(within(report).getAllByText('123,45 EUR')).toHaveLength(205);
  expect(within(report).getByText('Devolución parcial')).toBeInTheDocument();
  expect(within(report).getByText('Devolución revertida')).toBeInTheDocument();
  expect(within(report).getAllByText('Sin devolución')).toHaveLength(203);
});

it('presenta el rango vacío sin filas y no imprime si Rust rechaza un rango excesivo', async () => {
  const user = userEvent.setup();
  render(<SalesPrintView shopName="Tienda de prueba" currency="EUR" />);
  await selectRange(user);
  call.mockResolvedValueOnce({ from_date: '2026-09-25', to_date: '2026-09-26', total: 0, total_lines: 0, total_returns: 0, total_return_lines: 0, sales: [], sale_lines: [], returns: [], return_lines: [] } as never);
  call.mockResolvedValueOnce(undefined as never);
  await user.click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  await waitFor(() => expect(call).toHaveBeenCalledTimes(2));
  const report = screen.getByRole('article', { name: 'Reporte de ventas por fechas' });
  expect(within(report).getByText('No hay ventas en este rango.')).toBeInTheDocument();
  expect(within(report).queryByRole('table')).not.toBeInTheDocument();
  expect(screen.getByText('0 ventas incluidas', { selector: '.print-count' })).toBeInTheDocument();

  call.mockClear();
  call.mockRejectedValueOnce('El rango contiene 2001 ventas; el máximo es 2000. Reduce el rango de fechas antes de imprimir.');
  await user.click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Reduce el rango de fechas'));
  expect(call).toHaveBeenCalledTimes(1);
  expect(call).not.toHaveBeenCalledWith('print_report');
  expect(screen.queryByRole('article', { name: 'Reporte de ventas por fechas' })).not.toBeInTheDocument();
});
