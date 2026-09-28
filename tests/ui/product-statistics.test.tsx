import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ProductStatisticsView } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));
const call = vi.mocked(invoke);
beforeEach(() => {
  call.mockReset().mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: { from_date: string; to_date: string } };
    expect(kind).toBe('product_statistics');
    const common = { code: 'P1', name: 'Pienso', unit: 'unidad', active: true, product_id: 'p1', returned_quantity: '1000' };
    return {
      ...payload,
      sold: payload.from_date === '2026-05-01' ? [{ ...common, sold_quantity: '3000' }] : [{ ...common, sold_quantity: '1000' }],
      without_sales: [{ code: 'P2', name: 'Arena', unit: 'kg', active: true, product_id: 'p2', sold_quantity: '0', returned_quantity: '0' }],
    } as never;
  });
});
afterEach(() => cleanup());

it('envía el rango visible y actualiza ventas, devoluciones y vista sin ventas', async () => {
  const actor = userEvent.setup();
  render(<ProductStatisticsView />);
  fireEvent.change(screen.getByLabelText('Desde'), { target: { value: '2026-05-01' } });
  fireEvent.change(screen.getByLabelText('Hasta'), { target: { value: '2026-05-31' } });
  expect(await screen.findByText('3 unidad')).toBeInTheDocument();
  expect(screen.getByText('1 unidad')).toBeInTheDocument();
  expect(screen.getByText('Rango inclusivo: 2026-05-01 a 2026-05-31.')).toBeInTheDocument();
  expect(call).toHaveBeenLastCalledWith('action', { kind: 'product_statistics', payload: { from_date: '2026-05-01', to_date: '2026-05-31' } });
  await actor.click(screen.getByRole('tab', { name: 'Activos sin ventas en el periodo' }));
  expect(within(screen.getByRole('table')).getByText('Arena')).toBeInTheDocument();
  expect(within(screen.getByRole('table')).getAllByText('0 kg')).toHaveLength(2);
  await actor.click(screen.getByRole('tab', { name: 'Más vendidos' }));
  fireEvent.change(screen.getByLabelText('Desde'), { target: { value: '2026-05-02' } });
  expect(await screen.findByText('Rango inclusivo: 2026-05-02 a 2026-05-31.')).toBeInTheDocument();
  expect(call).toHaveBeenLastCalledWith('action', { kind: 'product_statistics', payload: { from_date: '2026-05-02', to_date: '2026-05-31' } });
});
