import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn() }));

const invokeMock = vi.mocked(invoke);
const confirmMock = vi.mocked(confirm);
type Role = 'Admin' | 'Empleado';

function backend(role: Role, options: { authority?: 'admin' | 'author' | null; within?: boolean; status?: 'active' | 'reversed'; reject?: string; staleAfterError?: boolean } = {}) {
  let status = options.status ?? 'active';
  let stock = 2000;
  let historyReads = 0;
  let snapshotReads = 0;
  const undoPayloads: Record<string, unknown>[] = [];
  const user = { id: role === 'Admin' ? 'admin-1' : 'employee-1', username: role === 'Admin' ? 'owner' : 'luis', role };
  const product = { id: 'product-1', name: 'Alimento', code: 'FOOD', barcode: '', category: 'Comida', price: 1000, cash_price: 1000, unit: 'unidad', stock, active: 1 };
  const config = { shop_name: 'Tienda', currency: 'EUR', quantity_decimals: 3 };
  invokeMock.mockImplementation(async (_command, args) => {
    const { kind, payload } = args as { kind: string; payload: Record<string, unknown> };
    if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user } as never;
    if (kind === 'admin_recovery_status') return { configured: true } as never;
    if (kind === 'snapshot') {
      snapshotReads++;
      if (role === 'Empleado') return { products: [{ ...product, stock }], suppliers: [], config, active_shift: null } as never;
      return { products: [{ ...product, stock }], inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [], cash_sessions: [], cash_movements: [], suppliers: [], imports: [], config, backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [] } as never;
    }
    if (kind === 'sales_history') {
      historyReads++;
      const within = options.within ?? true;
      const authority = options.authority === undefined ? role === 'Admin' ? 'admin' : 'author' : options.authority;
      return {
        sales: [{ id: 'sale-001', created_at: '2026-09-24 09:00:00', total: 1000, payment: 'efectivo' }],
        sale_lines: [{ id: 'line-1', sale_id: 'sale-001', product_id: 'product-1', description: 'Alimento', code: 'FOOD', price: 1000, quantity: 1000, total: 1000, returned: status === 'active' ? 1000 : 0 }],
        returns: [{ id: 'return-001', sale_id: 'sale-001', created_at: '2026-09-24 10:00:00', reason: 'Cambio', total: 1000, author_username: 'luis', status, reversed_at: status === 'reversed' ? '2026-09-24 11:00:00' : null, reversed_by_username: status === 'reversed' ? 'owner' : null, within_undo_window: within, undo_authority: status === 'active' && within ? authority : null, can_undo: status === 'active' && within && authority !== null }],
        return_lines: [{ return_id: 'return-001', sale_line_id: 'line-1', quantity: 1000 }], total: 1,
      } as never;
    }
    if (kind === 'return_undo') {
      undoPayloads.push(payload);
      if (options.reject) {
        if (options.staleAfterError) status = 'reversed';
        throw new Error(options.reject);
      }
      status = 'reversed';
      stock = 1000;
      return { id: 'reversal-001', return_id: 'return-001', cash: 'compensation' } as never;
    }
    throw new Error(`Unexpected operation: ${kind}`);
  });
  return { undoPayloads, get historyReads() { return historyReads; }, get snapshotReads() { return snapshotReads; } };
}

async function showSales(role: Role) {
  const user = userEvent.setup();
  render(<App />);
  await user.click(await screen.findByRole('button', { name: /Ventas/ }));
  await screen.findByRole('heading', { name: 'Devoluciones de esta página' });
  await screen.findByText('Cambio');
  return user;
}

describe('reversión de devolución en el historial', () => {
  beforeEach(() => { invokeMock.mockReset(); confirmMock.mockReset(); });
  afterEach(() => cleanup());

  it.each([
    ['Admin', 'admin', true, 'active', true],
    ['Empleado', 'author', true, 'active', true],
    ['Empleado', null, true, 'active', false],
    ['Empleado', 'author', false, 'active', false],
    ['Admin', 'admin', true, 'reversed', false],
  ] as const)('visibilidad para %s con autoridad %s, plazo %s y estado %s', async (role, authority, within, status, visible) => {
    backend(role, { authority, within, status });
    await showSales(role);
    expect(Boolean(screen.queryByRole('button', { name: 'Revertir devolución' }))).toBe(visible);
  });

  it('cancela sin mutar y después confirma, refresca historial y snapshot', async () => {
    const state = backend('Empleado');
    confirmMock.mockResolvedValueOnce(false as never).mockResolvedValueOnce(true as never);
    const user = await showSales('Empleado');
    await user.type(screen.getByLabelText(/^Motivo de reversión/), 'Error al registrar');
    await user.click(screen.getByRole('button', { name: 'Revertir devolución' }));
    expect(confirmMock).toHaveBeenCalledOnce();
    expect(state.undoPayloads).toHaveLength(0);
    expect(screen.getByLabelText(/^Motivo de reversión/)).toHaveValue('Error al registrar');
    await user.click(screen.getByRole('button', { name: 'Revertir devolución' }));
    await waitFor(() => expect(state.undoPayloads).toHaveLength(1));
    expect(state.undoPayloads[0]).toEqual({ return_id: 'return-001', reason: 'Error al registrar', request_key: expect.any(String) });
    expect(confirmMock.mock.calls[1][0]).toContain('El cierre original se conservará');
    expect(confirmMock.mock.calls[1][0]).not.toMatch(/reembolso externo|reembolso completado/i);
    await waitFor(() => expect(state.historyReads).toBeGreaterThanOrEqual(2));
    await waitFor(() => expect(state.snapshotReads).toBeGreaterThanOrEqual(2));
    expect(await screen.findByText('Revertida por owner')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Revertir devolución' })).not.toBeInTheDocument();
    expect(screen.getByText('Devolución revertida. Historial y existencias actualizados.')).toBeInTheDocument();
  });

  it('muestra el rechazo por stock agotado y recarga el historial sin afirmar éxito', async () => {
    const state = backend('Admin', { reject: 'Existencias insuficientes' });
    confirmMock.mockResolvedValue(true as never);
    const user = await showSales('Admin');
    await user.type(screen.getByLabelText(/^Motivo de reversión/), 'Corrección');
    await user.click(screen.getByRole('button', { name: 'Revertir devolución' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Existencias insuficientes');
    await waitFor(() => expect(state.historyReads).toBeGreaterThanOrEqual(2));
    expect(state.snapshotReads).toBeGreaterThanOrEqual(2);
    expect(screen.queryByText('Devolución revertida. Historial y existencias actualizados.')).not.toBeInTheDocument();
  });

  it('retira la acción cuando Rust comunica un estado obsoleto', async () => {
    const state = backend('Empleado', { reject: 'La devolución ya fue revertida', staleAfterError: true });
    confirmMock.mockResolvedValue(true as never);
    const user = await showSales('Empleado');
    await user.type(screen.getByLabelText(/^Motivo de reversión/), 'Corrección');
    await user.click(screen.getByRole('button', { name: 'Revertir devolución' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('La devolución ya fue revertida');
    await waitFor(() => expect(state.historyReads).toBeGreaterThanOrEqual(2));
    expect(await screen.findByText('Revertida por owner')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Revertir devolución' })).not.toBeInTheDocument();
  });
});
