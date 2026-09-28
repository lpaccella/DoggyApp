import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, expect, it, vi } from 'vitest';
import { ProductStatisticsView, StatisticsView } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
const call = vi.mocked(invoke);
afterEach(() => { cleanup(); call.mockReset(); vi.restoreAllMocks(); });

it('imprime las cinco vistas, sus filtros y la ganancia desconocida sin convertirla en cero', async () => {
  const user = userEvent.setup();
  const known = { start: '2026-05-01', end_exclusive: '2026-06-01', net_sales_cents: '12345', net_profit_cents: '2345', profit_complete: true, unknown_cost_lines: 0 };
  const unknown = { ...known, net_profit_cents: null, profit_complete: false, unknown_cost_lines: 2 };
  const data = {
    daily: [{ ...unknown, end_exclusive: '2026-05-02', shift: 'manana' }, { ...known, start: '2026-06-01', end_exclusive: '2026-06-02', shift: 'tarde' }],
    weekly: [{ ...unknown, end_exclusive: '2026-05-08' }],
    monthly: [known],
    semesters: [{ ...known, end_exclusive: '2026-07-01' }],
    yearly: [{ ...known, end_exclusive: '2027-01-01' }],
  };
  call.mockResolvedValue(undefined as never);
  render(<StatisticsView data={data} loading={false} error={null} currency="EUR" shopName="Tienda de prueba" refresh={async () => {}} printSelected onPrintSelect={() => {}} />);
  const panel = screen.getByRole('region', { name: 'Estadísticas imprimibles' });
  fireEvent.change(within(panel).getByLabelText('Desde (inicio del periodo)'), { target: { value: '2026-05-01' } });
  fireEvent.change(within(panel).getByLabelText('Hasta (inicio del periodo)'), { target: { value: '2026-05-31' } });
  const choices = [
    ['Diaria por turno', 'Estadísticas de venta · Diaria por turno'],
    ['Semanal', 'Estadísticas de venta · Semanal'],
    ['Mensual', 'Estadísticas de venta · Mensual'],
    ['Semestral', 'Estadísticas de venta · Semestral'],
    ['Anual', 'Estadísticas de venta · Anual'],
  ];
  for (const [tab, title] of choices) {
    await user.click(within(panel).getByRole('tab', { name: tab }));
    await user.click(within(panel).getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
    const report = within(panel).getByRole('article', { name: 'Reporte de estadísticas por periodo' });
    expect(within(report).getByText(title)).toBeInTheDocument();
    expect(within(report).getByText(/Desde 2026-05-01 hasta 2026-05-31/)).toBeInTheDocument();
    expect(within(report).getByRole('time').getAttribute('datetime')).toMatch(/^\d{4}-\d\d-\d\dT/);
    expect(within(report).getAllByRole('row')).toHaveLength(2);
    expect(within(report).getByText('123,45 EUR')).toBeInTheDocument();
    if (tab === 'Diaria por turno' || tab === 'Semanal') {
      expect(within(report).getByText('Desconocida')).toBeInTheDocument();
      expect(within(report).getByText('2 línea(s) sin coste histórico')).toBeInTheDocument();
      expect(within(report).queryByText('0,00 EUR')).not.toBeInTheDocument();
    }
  }
  expect(call).toHaveBeenCalledTimes(5);
  expect(call.mock.calls.every(([command]) => command === 'print_report')).toBe(true);

  fireEvent.change(within(panel).getByLabelText('Desde (inicio del periodo)'), { target: { value: '2030-01-01' } });
  fireEvent.change(within(panel).getByLabelText('Hasta (inicio del periodo)'), { target: { value: '2030-12-31' } });
  await user.click(within(panel).getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  const empty = within(panel).getByRole('article', { name: 'Reporte de estadísticas por periodo' });
  expect(within(empty).getByText('No hay ventas ni devoluciones para este periodo.')).toBeInTheDocument();
  expect(within(empty).queryByRole('table')).not.toBeInTheDocument();
});

it('imprime solo el tab de producto y rango recibidos de Rust, incluido un resultado vacío', async () => {
  const user = userEvent.setup();
  call.mockImplementation(async (command, args) => {
    if (command === 'print_report') return undefined as never;
    const { kind, payload } = args as { kind: string; payload: { from_date: string; to_date: string } };
    expect(kind).toBe('product_statistics');
    return { ...payload, sold: [{ product_id: 'p1', name: 'Pienso', code: 'P1', unit: 'unidad', active: true, sold_quantity: '3000', returned_quantity: '1000' }], without_sales: [] } as never;
  });
  render(<ProductStatisticsView shopName="Tienda de prueba" />);
  const panel = screen.getByRole('region', { name: 'Productos por periodo' });
  fireEvent.change(within(panel).getByLabelText('Desde'), { target: { value: '2026-05-01' } });
  fireEvent.change(within(panel).getByLabelText('Hasta'), { target: { value: '2026-05-31' } });
  await waitFor(() => expect(within(panel).getByText('3 unidad')).toBeInTheDocument());
  await user.click(within(panel).getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  let report = within(panel).getByRole('article', { name: 'Reporte de productos por periodo' });
  expect(within(report).getByText('Productos por periodo · Más vendidos')).toBeInTheDocument();
  expect(within(report).getByText(/Desde 2026-05-01 hasta 2026-05-31/)).toBeInTheDocument();
  expect(within(report).getByRole('time').getAttribute('datetime')).toMatch(/^\d{4}-\d\d-\d\dT/);
  expect(within(report).getByText('Pienso')).toBeInTheDocument();
  expect(within(report).getByText('3 unidad')).toBeInTheDocument();
  expect(within(report).getByText('1 unidad')).toBeInTheDocument();
  await user.click(within(panel).getByRole('tab', { name: 'Activos sin ventas en el periodo' }));
  await user.click(within(panel).getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  report = within(panel).getByRole('article', { name: 'Reporte de productos por periodo' });
  expect(within(report).getByText('Productos por periodo · Activos sin ventas en el periodo')).toBeInTheDocument();
  expect(within(report).getByText('No hay productos activos sin ventas en este periodo.')).toBeInTheDocument();
  expect(within(report).queryByRole('table')).not.toBeInTheDocument();
  expect(call.mock.calls.filter(([command]) => command === 'print_report')).toHaveLength(2);
});
