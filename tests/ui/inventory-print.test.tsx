import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, expect, it, vi } from 'vitest';
import { InventoryPrintView } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
const call = vi.mocked(invoke);
afterEach(() => { cleanup(); call.mockReset(); vi.restoreAllMocks(); });

it('imprime el estado consultado con unidades, kg, stock cero e inactivos sin costes', async () => {
  call.mockResolvedValueOnce(undefined as never);
  render(<InventoryPrintView shopName="Tienda de prueba" products={[
    { id: 'a', name: 'Alimento con un nombre largo que debe ajustarse en la tabla', code: 'ALI-1', stock: 1250, unit: 'kg', active: 1, cost: 9000 },
    { id: 'b', name: 'Arena', code: 'ARE-2', stock: 5, unit: 'kg', active: 1, cost: 1000 },
    { id: 'c', name: 'Correa', code: 'COR-3', stock: 2000, unit: 'unidad', active: 0, cost: 500 },
    { id: 'd', name: 'Juguete', code: 'JUG-4', stock: 0, unit: 'unidad', active: 1, cost: 800 },
  ]} />);
  const report = screen.getByRole('article', { name: 'Reporte de existencias actuales' });
  expect(screen.getByText('4 productos', { selector: '.print-count' })).toBeInTheDocument();
  expect(within(report).getByText('Tienda de prueba')).toBeInTheDocument();
  expect(within(report).getByRole('time').getAttribute('datetime')).toMatch(/^\d{4}-\d\d-\d\dT/);
  const rows = within(report).getAllByRole('row').slice(1);
  expect(rows).toHaveLength(4);
  expect(rows.map(row => within(row).getAllByRole('cell').map(cell => cell.textContent))).toEqual([
    ['Alimento con un nombre largo que debe ajustarse en la tabla', 'ALI-1', '1,25', 'kg'],
    ['Arena', 'ARE-2', '0,005', 'kg'],
    ['Correa', 'COR-3', '2', 'unidad'],
    ['Juguete', 'JUG-4', '0', 'unidad'],
  ]);
  expect(within(report).queryByText(/coste/i)).not.toBeInTheDocument();
  expect(within(report).queryByRole('button')).not.toBeInTheDocument();
  await userEvent.setup().click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  expect(call).toHaveBeenCalledWith('print_report');
});

it('consulta todos los movimientos antes de imprimir y bloquea la impresión si se supera el límite', async () => {
  const user = userEvent.setup();
  render(<InventoryPrintView shopName="Tienda de prueba" products={[]} />);
  await user.selectOptions(screen.getByLabelText('Reporte'), 'movements');
  await user.type(screen.getByLabelText('Desde'), '2026-09-25');
  await user.type(screen.getByLabelText('Hasta'), '2026-09-26');
  const movements = Array.from({ length: 501 }, (_, index) => ({ id: `m${index}`, name: 'Arena', code: 'ARE-1', kind: 'entrada', quantity: 1000, unit: 'unidad', reason: 'Recepción', created_at: index === 0 ? '2026-09-25 00:00:00' : '2026-09-26 23:59:59' }));
  call.mockResolvedValueOnce({ from_date: '2026-09-25', to_date: '2026-09-26', total: movements.length, movements } as never);
  call.mockResolvedValueOnce(undefined as never);
  await user.click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  await waitFor(() => expect(call).toHaveBeenCalledTimes(2));
  expect(call).toHaveBeenNthCalledWith(1, 'action', { kind: 'stock_history_report', payload: { from_date: '2026-09-25', to_date: '2026-09-26' } });
  expect(call).toHaveBeenNthCalledWith(2, 'print_report');
  const report = screen.getByRole('article', { name: 'Reporte de movimientos de inventario' });
  expect(within(report).getByText(/Desde 2026-09-25 hasta 2026-09-26/)).toBeInTheDocument();
  expect(report.querySelector('.catalog-print-summary p:last-child')?.textContent).toBe('501 movimientos');
  expect(within(report).getAllByRole('row')).toHaveLength(502);
  expect(within(report).getByText('2026-09-25 00:00:00')).toBeInTheDocument();

  call.mockClear();
  call.mockRejectedValueOnce('El rango contiene 2001 movimientos; el máximo es 2000. Reduce el rango de fechas antes de imprimir.');
  await user.click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Reduce el rango de fechas'));
  expect(call).toHaveBeenCalledTimes(1);
  expect(call).not.toHaveBeenCalledWith('print_report');
});
