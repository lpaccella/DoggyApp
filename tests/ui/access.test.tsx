import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => true,
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
  confirm: vi.fn(),
}));

const invokeMock = vi.mocked(invoke);
const confirmMock = vi.mocked(confirm);

describe('alta inicial', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock
      .mockResolvedValueOnce({ needs_bootstrap: true, authenticated: false, user: null } as never)
      .mockResolvedValueOnce(undefined as never)
      .mockRejectedValueOnce(new Error('sesión simulada no disponible'));
  });

  afterEach(() => cleanup());

  it('crea el primer Admin y, si el login falla, pide iniciar sesión con esas credenciales', async () => {
    const user = userEvent.setup();
    render(<App />);

    await screen.findByRole('heading', { name: 'Crea el primer administrador' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'luciano');
    await user.type(screen.getByLabelText('Contraseña'), 'una-clave-larga-123');
    await user.type(screen.getByLabelText('Repite la contraseña'), 'una-clave-larga-123');
    await user.click(screen.getByRole('button', { name: 'Crear administrador y entrar' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'El administrador se creó, pero no se pudo abrir la sesión',
    );
    expect(screen.getByRole('heading', { name: 'Inicia sesión' })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(1, 'action', {
      kind: 'auth_status',
      payload: {},
    });
    expect(invokeMock).toHaveBeenNthCalledWith(2, 'action', {
      kind: 'admin_bootstrap',
      payload: { username: 'luciano', password: 'una-clave-larga-123' },
    });
    expect(invokeMock).toHaveBeenNthCalledWith(3, 'action', {
      kind: 'auth_login',
      payload: { username: 'luciano', password: 'una-clave-larga-123' },
    });
  });

  it('password_length: exige ocho puntos de código Unicode al crear el primer Admin', async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'Crea el primer administrador' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'luciano');
    fireEvent.change(screen.getByLabelText('Contraseña'), { target: { value: '😀'.repeat(7) } });
    fireEvent.change(screen.getByLabelText('Repite la contraseña'), { target: { value: '😀'.repeat(7) } });
    await user.click(screen.getByRole('button', { name: 'Crear administrador y entrar' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('al menos 8 caracteres');
    expect(invokeMock).toHaveBeenCalledTimes(1);

    fireEvent.change(screen.getByLabelText('Contraseña'), { target: { value: '😀'.repeat(8) } });
    fireEvent.change(screen.getByLabelText('Repite la contraseña'), { target: { value: '😀'.repeat(8) } });
    await user.click(screen.getByRole('button', { name: 'Crear administrador y entrar' }));
    expect(invokeMock).toHaveBeenNthCalledWith(2, 'action', { kind: 'admin_bootstrap', payload: { username: 'luciano', password: '😀'.repeat(8) } });
  });
});

const snapshot = {
  products: [], inventory_capital: '0', movements: [], sales: [], sale_lines: [], returns: [],
  cash_sessions: [], cash_movements: [], suppliers: [], imports: [],
  config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 },
  backup_destination: null, last_backup: null, backup_error: null, data_path: '', attachments: [],
};

describe('recuperación de Admin', () => {
  afterEach(() => cleanup());

  it('bloquea el workspace hasta generar y confirmar que se guardó el código', async () => {
    const code = 'a'.repeat(64);
    let configured = false;
    let enrollAttempts = 0;
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind, payload } = args as { kind: string; payload: Record<string, string> };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never;
      if (kind === 'admin_recovery_status') return { configured } as never;
      if (kind === 'admin_recovery_enroll') {
        enrollAttempts++;
        if (payload.current_password !== 'clave-admin-actual') throw new Error('contraseña incorrecta: valor privado');
        configured = true;
        return { recovery_code: code } as never;
      }
      if (kind === 'snapshot') return snapshot as never;
      throw new Error(`Acción inesperada: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'Configura tu recuperación' });
    expect(screen.queryByRole('button', { name: 'Usuarios' })).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('action', { kind: 'snapshot', payload: {} });
    await user.type(screen.getByLabelText('Contraseña actual'), 'incorrecta');
    await user.click(screen.getByRole('button', { name: 'Generar código de recuperación' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Comprueba la contraseña actual');
    expect(screen.queryByText('valor privado')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Contraseña actual')).toHaveValue('');
    expect(invokeMock).not.toHaveBeenCalledWith('action', { kind: 'snapshot', payload: {} });

    await user.type(screen.getByLabelText('Contraseña actual'), 'clave-admin-actual');
    await user.click(screen.getByRole('button', { name: 'Generar código de recuperación' }));
    await waitFor(() => expect(enrollAttempts).toBe(2));
    expect(invokeMock.mock.calls.filter(([, args]) => args?.kind === 'admin_recovery_enroll')[1][1]).toEqual({ kind: 'admin_recovery_enroll', payload: { current_password: 'clave-admin-actual' } });
    expect(await screen.findByText(code)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Entrar a la tienda' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Usuarios' })).not.toBeInTheDocument();
    await user.click(screen.getByLabelText('Confirmo que guardé el código'));
    await user.click(screen.getByRole('button', { name: 'Entrar a la tienda' }));
    expect(await screen.findByRole('button', { name: 'Usuarios' })).toBeInTheDocument();
    expect(screen.queryByText(code)).not.toBeInTheDocument();
    expect(enrollAttempts).toBe(2);
    expect(invokeMock.mock.calls.filter(([, args]) => args?.kind === 'admin_recovery_enroll')[1][1]).toEqual({ kind: 'admin_recovery_enroll', payload: { current_password: 'clave-admin-actual' } });
  });

  it('borra el código visible al salir antes de confirmar', async () => {
    const code = 'b'.repeat(64);
    let authenticated = true;
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind } = args as { kind: string };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated, user: authenticated ? { id: 'admin-1', username: 'ana', role: 'Admin' } : null } as never;
      if (kind === 'admin_recovery_status') return { configured: false } as never;
      if (kind === 'admin_recovery_enroll') return { recovery_code: code } as never;
      if (kind === 'auth_logout') { authenticated = false; return { authenticated: false } as never; }
      throw new Error(`Acción inesperada: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'Configura tu recuperación' });
    await user.type(screen.getByLabelText('Contraseña actual'), 'clave-admin-actual');
    await user.click(screen.getByRole('button', { name: 'Generar código de recuperación' }));
    expect(await screen.findByText(code)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Cerrar sesión' }));
    expect(await screen.findByRole('heading', { name: 'Inicia sesión' })).toBeInTheDocument();
    expect(screen.queryByText(code)).not.toBeInTheDocument();
  });

  it('recupera la contraseña, muestra errores genéricos y exige un código nuevo al volver a entrar', async () => {
    const oldCode = 'c'.repeat(64);
    const newCode = 'd'.repeat(64);
    let password = 'clave-anterior-2026';
    let authenticated = false;
    let configured = true;
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind, payload } = args as { kind: string; payload: Record<string, string> };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated, user: authenticated ? { id: 'admin-1', username: 'ana', role: 'Admin' } : null } as never;
      if (kind === 'auth_recovery_reset') {
        if (payload.username !== 'ana' || payload.recovery_code !== oldCode) throw new Error('Credenciales inválidas: dato privado');
        password = payload.new_password;
        configured = false;
        authenticated = false;
        return { ok: true } as never;
      }
      if (kind === 'auth_login') {
        if (payload.username !== 'ana' || payload.password !== password) throw new Error('Credenciales inválidas');
        authenticated = true;
        return { authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never;
      }
      if (kind === 'admin_recovery_status') return { configured } as never;
      if (kind === 'admin_recovery_enroll') { configured = true; return { recovery_code: newCode } as never; }
      if (kind === 'snapshot') return snapshot as never;
      throw new Error(`Acción inesperada: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'Inicia sesión' });
    await user.click(screen.getByRole('button', { name: 'Olvidé mi contraseña' }));
    await screen.findByRole('heading', { name: 'Recuperar contraseña' });
    const fillRecovery = (code: string, confirmation: string) => {
      fireEvent.change(screen.getByLabelText('Nombre de acceso'), { target: { value: 'ana' } });
      fireEvent.change(screen.getByLabelText('Código de recuperación'), { target: { value: code } });
      fireEvent.change(screen.getByLabelText('Nueva contraseña'), { target: { value: 'clave-nueva-2026' } });
      fireEvent.change(screen.getByLabelText('Confirmar nueva contraseña'), { target: { value: confirmation } });
    };
    fillRecovery(oldCode, 'otra-clave-2026');
    await user.click(screen.getByRole('button', { name: 'Restablecer contraseña' }));
    expect(screen.getByRole('alert')).toHaveTextContent('no coinciden');
    expect(invokeMock).not.toHaveBeenCalledWith('action', expect.objectContaining({ kind: 'auth_recovery_reset' }));
    fillRecovery('0'.repeat(64), 'clave-nueva-2026');
    await user.click(screen.getByRole('button', { name: 'Restablecer contraseña' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Revisa el usuario y el código');
    expect(screen.queryByText('dato privado')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Código de recuperación')).toHaveValue('');
    expect(screen.getByLabelText('Nueva contraseña')).toHaveValue('');
    fillRecovery(oldCode, 'clave-nueva-2026');
    await user.click(screen.getByRole('button', { name: 'Restablecer contraseña' }));
    expect(await screen.findByRole('heading', { name: 'Inicia sesión' })).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Contraseña actualizada');
    expect(screen.queryByText(oldCode)).not.toBeInTheDocument();
    await user.type(screen.getByLabelText('Nombre de acceso'), 'ana');
    await user.type(screen.getByLabelText('Contraseña'), 'clave-anterior-2026');
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo iniciar sesión');
    await user.type(screen.getByLabelText('Contraseña'), 'clave-nueva-2026');
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    await screen.findByRole('heading', { name: 'Configura tu recuperación' });
    expect(screen.queryByRole('button', { name: 'Usuarios' })).not.toBeInTheDocument();
    await user.type(screen.getByLabelText('Contraseña actual'), 'clave-nueva-2026');
    await user.click(screen.getByRole('button', { name: 'Generar código de recuperación' }));
    expect(await screen.findByText(newCode)).toBeInTheDocument();
    await user.click(screen.getByLabelText('Confirmo que guardé el código'));
    await user.click(screen.getByRole('button', { name: 'Entrar a la tienda' }));
    expect(await screen.findByRole('button', { name: 'Usuarios' })).toBeInTheDocument();
    expect(screen.queryByText(newCode)).not.toBeInTheDocument();
  });
});

describe('contraseña propia de Admin', () => {
  afterEach(() => cleanup());

  const fillForm = (current: string, next: string, confirmation: string) => {
    fireEvent.change(screen.getByLabelText('Contraseña actual'), { target: { value: current } });
    fireEvent.change(screen.getByLabelText('Nueva contraseña'), { target: { value: next } });
    fireEvent.change(screen.getByLabelText('Confirmar nueva contraseña'), { target: { value: confirmation } });
  };

  it('valida coincidencia, ocho caracteres Unicode y máximo de bytes sin invocar Rust', async () => {
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind } = args as { kind: string };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never;
      if (kind === 'admin_recovery_status') return { configured: true } as never;
      if (kind === 'snapshot') return snapshot as never;
      if (kind === 'user_list') return { users: [] } as never;
      throw new Error(`Unexpected operation: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    expect(await screen.findByRole('heading', { name: 'Mi cuenta · Cambiar contraseña' })).toBeInTheDocument();

    fillForm('actual-secreta', 'abcdefgh', 'abcdefgi');
    await user.click(screen.getByRole('button', { name: 'Cambiar mi contraseña' }));
    expect(screen.getByRole('alert')).toHaveTextContent('no coinciden');
    expect(screen.getByLabelText('Contraseña actual')).toHaveValue('');
    expect(screen.getByLabelText('Nueva contraseña')).toHaveValue('');
    expect(screen.getByLabelText('Confirmar nueva contraseña')).toHaveValue('');

    fillForm('actual-secreta', '猫'.repeat(7), '猫'.repeat(7));
    await user.click(screen.getByRole('button', { name: 'Cambiar mi contraseña' }));
    expect(screen.getByRole('alert')).toHaveTextContent('al menos 8 caracteres');

    fillForm('actual-secreta', '😀'.repeat(257), '😀'.repeat(257));
    await user.click(screen.getByRole('button', { name: 'Cambiar mi contraseña' }));
    expect(screen.getByRole('alert')).toHaveTextContent('como máximo 1024 bytes');
    expect(invokeMock.mock.calls.map(([, args]) => args?.kind)).toEqual(['auth_status', 'admin_recovery_status', 'snapshot', 'user_list']);
  });

  it('limpia los campos ante un error y vuelve al login tras el cambio correcto', async () => {
    let authenticated = true;
    let changeAttempts = 0;
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind } = args as { kind: string };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated, user: authenticated ? { id: 'admin-1', username: 'ana', role: 'Admin' } : null } as never;
      if (kind === 'admin_recovery_status') return { configured: true } as never;
      if (kind === 'snapshot') return snapshot as never;
      if (kind === 'user_list') return { users: [] } as never;
      if (kind === 'admin_change_own_password') {
        if (++changeAttempts === 1) throw new Error('contraseña incorrecta: secreto-actual');
        authenticated = false;
        return { ok: true } as never;
      }
      throw new Error(`Unexpected operation: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByRole('heading', { name: 'Mi cuenta · Cambiar contraseña' });
    fillForm('secreto-actual', '猫'.repeat(8), '猫'.repeat(8));
    await user.click(screen.getByRole('button', { name: 'Cambiar mi contraseña' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('Comprueba la contraseña actual');
    expect(screen.queryByText(/secreto-actual/)).not.toBeInTheDocument();
    expect(screen.getByLabelText('Contraseña actual')).toHaveValue('');
    expect(screen.getByLabelText('Nueva contraseña')).toHaveValue('');
    expect(screen.getByLabelText('Confirmar nueva contraseña')).toHaveValue('');
    expect(screen.queryByRole('heading', { name: 'Inicia sesión' })).not.toBeInTheDocument();

    fillForm('secreto-actual', '😀'.repeat(256), '😀'.repeat(256));
    await user.click(screen.getByRole('button', { name: 'Cambiar mi contraseña' }));
    expect(await screen.findByRole('heading', { name: 'Inicia sesión' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Contraseña actual')).not.toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('action', {
      kind: 'admin_change_own_password',
      payload: { current_password: 'secreto-actual', new_password: '😀'.repeat(256) },
    });
    const changeCalls = invokeMock.mock.calls.filter(([, args]) => args?.kind === 'admin_change_own_password');
    expect(changeCalls).toHaveLength(2);
    expect(Object.keys(changeCalls[1][1]?.payload || {}).sort()).toEqual(['current_password', 'new_password']);
    expect(invokeMock.mock.calls.map(([, args]) => args?.kind)).toEqual([
      'auth_status', 'admin_recovery_status', 'snapshot', 'user_list', 'admin_change_own_password', 'admin_change_own_password', 'auth_status',
    ]);
  });
});

describe('Caja de Empleado', () => {
  afterEach(() => cleanup());

  it('consulta solo el estado de la caja abierta y no muestra el historial de Admin', async () => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (_command, args) => {
      const kind = (args as { kind: string }).kind;
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never;
      if (kind === 'snapshot') return { products: [], config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 }, active_shift: { business_date: '2026-09-24', shift: 'manana', opened_at: '2026-09-24 08:00:00' } } as never;
      if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
      if (kind === 'cash_status') return { business_date: '2026-09-24', shift: 'manana', opening: 2000, expected: 2200 } as never;
      throw new Error(`Unexpected operation: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Caja' }));
    expect(within(screen.getByRole('navigation', { name: 'Secciones de la tienda' })).getByRole('button', { name: 'Recepciones' }).querySelector('svg')?.querySelectorAll('path, circle').length).toBeGreaterThan(0);
    expect(await screen.findByText('Efectivo esperado')).toBeInTheDocument();
    expect(screen.getByText('20,00 EUR')).toBeInTheDocument();
    expect(screen.getByText('22,00 EUR')).toBeInTheDocument();
    expect(screen.queryByText('Historial diario por turno')).not.toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'cash_status', payload: {} });
    expect(invokeMock).not.toHaveBeenCalledWith('action', { kind: 'statistics', payload: {} });
  });

  it('abre, registra entrada y salida, cierra y refresca solo el turno actual', async () => {
    let cash: { business_date: string; shift: string; opening: number; expected: number } | null = null;
    const calls: { kind: string; payload: Record<string, string> }[] = [];
    confirmMock.mockReset().mockResolvedValue(true as never);
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind, payload } = args as { kind: string; payload: Record<string, string> };
      calls.push({ kind, payload });
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never;
      if (kind === 'snapshot') return { products: [], config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 }, active_shift: cash ? { business_date: cash.business_date, shift: cash.shift, opened_at: '2026-09-24 08:00:00' } : null } as never;
      if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
      if (kind === 'cash_status') return cash as never;
      if (kind === 'cash_open') {
        cash = { business_date: payload.business_date, shift: payload.shift, opening: 2000, expected: 2000 };
        return { id: 'cash-1', business_date: cash.business_date, shift: cash.shift } as never;
      }
      if (kind === 'cash_move') {
        if (!cash) throw new Error('No hay caja abierta');
        cash.expected += (payload.kind === 'entrada' ? 1 : -1) * Math.round(Number(payload.amount.replace(',', '.')) * 100);
        return { ok: true } as never;
      }
      if (kind === 'cash_close') {
        cash = null;
        return { expected: 2200, counted: 2200, difference: 0 } as never;
      }
      throw new Error(`Unexpected operation: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Caja' }));
    await screen.findByRole('button', { name: 'Abrir caja' });
    expect(screen.getByRole('button', { name: 'Registrar efectivo' })).toBeDisabled();
    await user.clear(screen.getByLabelText(/Fondo inicial/));
    await user.type(screen.getByLabelText(/Fondo inicial/), '20,00');
    await user.click(screen.getByRole('button', { name: 'Abrir caja' }));
    await screen.findByRole('heading', { name: 'Cerrar turno mañana' });
    const expected = screen.getByText('Efectivo esperado').closest('article')!;
    expect(within(expected).getByText('20,00 EUR')).toBeInTheDocument();

    await user.type(screen.getByLabelText('Importe'), '5,00');
    await user.type(screen.getByLabelText('Motivo'), 'Cambio');
    await user.click(screen.getByRole('button', { name: 'Registrar efectivo' }));
    await within(expected).findByText('25,00 EUR');
    await waitFor(() => expect(screen.getByLabelText('Importe')).toHaveValue(''));
    await user.selectOptions(screen.getByLabelText('Tipo'), 'salida');
    await user.type(screen.getByLabelText('Importe'), '3,00');
    await user.type(screen.getByLabelText('Motivo'), 'Transporte');
    await user.click(screen.getByRole('button', { name: 'Registrar efectivo' }));
    await within(expected).findByText('22,00 EUR');
    await waitFor(() => expect(screen.getByLabelText('Importe')).toHaveValue(''));

    await user.clear(screen.getByLabelText(/Efectivo contado/));
    await user.type(screen.getByLabelText(/Efectivo contado/), '22,00');
    await user.click(screen.getByRole('button', { name: 'Confirmar cierre' }));
    await screen.findByRole('button', { name: 'Abrir caja' });
    expect(screen.getByRole('button', { name: 'Registrar efectivo' })).toBeDisabled();
    expect(confirmMock).toHaveBeenCalledOnce();
    expect(calls.filter(call => call.kind === 'cash_status')).toHaveLength(5);
    expect(calls.filter(call => call.kind === 'cash_move').map(call => call.payload.kind)).toEqual(['entrada', 'salida']);
    expect(calls.find(call => call.kind === 'cash_open')?.payload).toMatchObject({ amount: '20,00', shift: 'manana' });
    expect(calls.find(call => call.kind === 'cash_close')?.payload).toMatchObject({ amount: '22,00', shift: 'manana' });
    expect(screen.queryByText('Historial diario por turno')).not.toBeInTheDocument();
    for (const name of ['Inventario', 'Estadísticas', 'Proveedores', 'Importar Excel', 'Usuarios', 'Copias y ajustes']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    }
    expect(invokeMock.mock.calls.every(([command]) => command === 'action')).toBe(true);
  });

  it('muestra error de consulta, permite reintentar y conserva el formulario tras un rechazo', async () => {
    let statusAttempts = 0;
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind } = args as { kind: string };
      if (kind === 'auth_status') return { needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never;
      if (kind === 'snapshot') return { products: [], config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 }, active_shift: null } as never;
      if (kind === 'sales_history') return { sales: [], sale_lines: [], total: 0 } as never;
      if (kind === 'cash_status') {
        if (++statusAttempts === 1) throw new Error('Consulta temporalmente indisponible');
        return null as never;
      }
      if (kind === 'cash_open') throw new Error('Ya hay una caja abierta');
      throw new Error(`Unexpected operation: ${kind}`);
    });

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Caja' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo consultar la caja abierta');
    expect(screen.queryByRole('button', { name: 'Abrir caja' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reintentar' }));
    await screen.findByRole('button', { name: 'Abrir caja' });
    await user.clear(screen.getByLabelText(/Fondo inicial/));
    await user.type(screen.getByLabelText(/Fondo inicial/), '20,00');
    await user.click(screen.getByRole('button', { name: 'Abrir caja' }));
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('Ya hay una caja abierta'));
    expect(screen.getByLabelText(/Fondo inicial/)).toHaveValue('20,00');
    expect(screen.queryByText('Historial diario por turno')).not.toBeInTheDocument();
  });
});

describe('sección Usuarios', () => {
  afterEach(() => cleanup());

  it('password_length: alta de Empleado rechaza siete caracteres y más de 1024 bytes', async () => {
    const admin = { id: 'admin-1', username: 'ana', role: 'Admin', active: true };
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: admin } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [admin] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', username: 'marta', role: 'Empleado', active: true } as never)
      .mockResolvedValueOnce({ users: [admin, { id: 'employee-1', username: 'marta', role: 'Empleado', active: true }] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.type(screen.getByLabelText('Nombre de acceso'), 'marta');
    const password = screen.getByLabelText('Contraseña');
    fireEvent.change(password, { target: { value: '😀'.repeat(7) } });
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('al menos 8 caracteres');
    expect(invokeMock).toHaveBeenCalledTimes(4);
    fireEvent.change(password, { target: { value: '😀'.repeat(257) } });
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));
    expect(screen.getByRole('alert')).toHaveTextContent('como máximo 1024 bytes');
    expect(invokeMock).toHaveBeenCalledTimes(4);
    fireEvent.change(password, { target: { value: '😀'.repeat(256) } });
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));
    expect(await screen.findByText('La cuenta de marta se creó correctamente.')).toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', { kind: 'user_create_employee', payload: { username: 'marta', password: '😀'.repeat(256) } });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('permite a Admin abrir Usuarios, carga la lista y no representa ningún hash', async () => {
    let resolveUsers!: (value: { users: unknown[] }) => void;
    const usersResponse = new Promise<{ users: unknown[] }>(resolve => { resolveUsers = resolve; });
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce(usersResponse as never);

    const user = userEvent.setup();
    render(<App />);
    const usersButton = await screen.findByRole('button', { name: 'Usuarios' });
    await user.click(usersButton);
    expect(screen.getByRole('status')).toHaveTextContent('Cargando usuarios');

    await act(async () => resolveUsers({ users: [
        { id: 'admin-1', username: 'ana', role: 'Admin', active: true, password_hash: 'secreto-hash-admin' },
        { id: 'employee-1', username: 'luis', role: 'Empleado', active: false, password_hash: 'secreto-hash-empleado' },
    ] }));

    expect(await screen.findByRole('heading', { name: 'Usuarios 2' })).toBeInTheDocument();
    expect(screen.getByRole('table')).toHaveTextContent('ana');
    expect(screen.getByRole('table')).toHaveTextContent('Admin');
    expect(screen.getByRole('table')).toHaveTextContent('Activo');
    expect(screen.getByRole('table')).toHaveTextContent('luis');
    expect(screen.getByRole('table')).toHaveTextContent('Empleado');
    expect(screen.getByRole('table')).toHaveTextContent('Inactivo');
    expect(screen.queryByText(/secreto-hash/)).not.toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith('action', { kind: 'user_list', payload: {} });
  });

  it('no muestra Usuarios ni solicita user_list en la sesión Empleado', async () => {
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'employee-1', username: 'luis', role: 'Empleado' } } as never)
      .mockResolvedValueOnce({ products: [], config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 }, active_shift: null } as never)
      .mockResolvedValueOnce({ sales: [], sale_lines: [], total: 0 } as never);

    render(<App />);

    expect(await screen.findByRole('heading', { name: 'Inicio' })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: 'Secciones de la tienda' });
    expect(within(nav).getAllByRole('button').map(button => button.textContent)).toEqual(['Inicio', 'Caja', 'Ventas', 'Envíos', 'Productos', 'Recepciones']);
    expect(screen.queryByRole('button', { name: 'Usuarios' })).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('action', { kind: 'user_list', payload: {} });
    expect(invokeMock).not.toHaveBeenCalledWith('action', { kind: 'statistics', payload: {} });
  });

  it('muestra el error de carga y permite reintentar hasta mostrar la lista vacía', async () => {
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockRejectedValueOnce(new Error('error simulado'))
      .mockResolvedValueOnce({ users: [] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo cargar la lista de usuarios');
    await user.click(screen.getByRole('button', { name: 'Reintentar' }));
    expect(await screen.findByText('Aún no hay cuentas de usuario.')).toBeInTheDocument();
  });

  it('crea un Empleado con solo usuario y contraseña y actualiza la lista', async () => {
    const admin = { id: 'admin-1', username: 'ana', role: 'Admin', active: true };
    const employee = { id: 'employee-2', username: 'marta', role: 'Empleado', active: true };
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [admin] } as never)
      .mockResolvedValueOnce(employee as never)
      .mockResolvedValueOnce({ users: [admin, employee] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByRole('table');
    await user.type(screen.getByLabelText('Nombre de acceso'), 'marta');
    await user.type(screen.getByLabelText('Contraseña'), 'clave-empleado-321');
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));

    const table = await screen.findByRole('table');
    expect(table).toHaveTextContent('marta');
    expect(table).toHaveTextContent('Empleado');
    expect(table).toHaveTextContent('Activo');
    expect(await screen.findByRole('status')).toHaveTextContent('La cuenta de marta se creó correctamente');
    expect(screen.getByLabelText('Contraseña')).toHaveValue('');
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', {
      kind: 'user_create_employee',
      payload: { username: 'marta', password: 'clave-empleado-321' },
    });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('muestra un error claro al fallar el alta y también limpia la contraseña', async () => {
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [] } as never)
      .mockRejectedValueOnce(new Error('UNIQUE constraint failed: users.username'));

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByText('Aún no hay cuentas de usuario.');
    await user.type(screen.getByLabelText('Nombre de acceso'), 'ana');
    await user.type(screen.getByLabelText('Contraseña'), 'clave-empleado-321');
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('Ese nombre de acceso ya está en uso');
    expect(screen.getByLabelText('Contraseña')).toHaveValue('');
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', {
      kind: 'user_create_employee',
      payload: { username: 'ana', password: 'clave-empleado-321' },
    });
    const createPayload = invokeMock.mock.calls[4][1]?.payload;
    expect(Object.keys(createPayload || {}).sort()).toEqual(['password', 'username']);
  });

  it('pide confirmación y muestra acciones según el estado sin ofrecerlas a Admin ni eliminados', async () => {
    confirmMock.mockReset().mockResolvedValueOnce(false);
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [
        { id: 'admin-1', username: 'ana', role: 'Admin', active: true },
        { id: 'employee-1', username: 'luis', role: 'Empleado', active: true },
        { id: 'employee-2', username: 'marta', role: 'Empleado', active: false },
        { id: 'employee-3', username: 'sofia', role: 'Empleado', active: false, deleted_at: '2026-09-24 10:00:00' },
      ] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByRole('table');
    expect(within(screen.getByRole('row', { name: /ana Admin Activo/ })).queryByRole('button')).not.toBeInTheDocument();
    const inactive = within(screen.getByRole('row', { name: /marta Empleado Inactivo/ }));
    expect(inactive.getByRole('button', { name: 'Reactivar marta' })).toBeInTheDocument();
    expect(inactive.getByRole('button', { name: 'Eliminar marta' })).toBeInTheDocument();
    expect(inactive.queryByRole('button', { name: 'Cambiar contraseña' })).not.toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /sofia Empleado Eliminado/ })).queryByRole('button')).not.toBeInTheDocument();
    expect(within(screen.getByRole('row', { name: /luis Empleado Activo/ })).getByRole('button', { name: 'Eliminar luis' })).toBeInTheDocument();

    await user.click(within(screen.getByRole('row', { name: /luis Empleado Activo/ })).getByRole('button', { name: 'Desactivar luis' }));

    expect(confirmMock).toHaveBeenCalledWith(expect.stringContaining('luis'), { title: 'Desactivar empleado', kind: 'warning' });
    expect(invokeMock).not.toHaveBeenCalledWith('action', expect.objectContaining({ kind: 'user_deactivate_employee' }));
    expect(screen.getByRole('table')).toHaveTextContent('luis');
    expect(invokeMock).toHaveBeenCalledTimes(4);
  });

  it('desactiva un empleado solo después de confirmar y actualiza su estado', async () => {
    confirmMock.mockReset().mockResolvedValueOnce(true);
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: true }] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', active: false } as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: false }] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Desactivar luis' }));

    const row = await screen.findByRole('row', { name: /luis Empleado Inactivo/ });
    expect(within(row).getByRole('button', { name: 'Reactivar luis' })).toBeInTheDocument();
    expect(within(row).getByRole('button', { name: 'Eliminar luis' })).toBeInTheDocument();
    expect(within(row).queryByRole('button', { name: 'Cambiar contraseña' })).not.toBeInTheDocument();
    expect(await screen.findByText('La cuenta de luis se desactivó.')).toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', { kind: 'user_deactivate_employee', payload: { user_id: 'employee-1' } });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('muestra un error claro y conserva la cuenta activa si falla la desactivación', async () => {
    confirmMock.mockReset().mockResolvedValueOnce(true);
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: true }] } as never)
      .mockRejectedValueOnce(new Error('backend unavailable'));

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Desactivar luis' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo desactivar la cuenta');
    expect(screen.getByRole('row', { name: /luis Empleado Activo/ })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledTimes(5);
  });

  it('reactiva un Empleado inactivo y refresca su estado y acciones', async () => {
    const inactive = { id: 'employee-1', username: 'luis', role: 'Empleado', active: false, deleted_at: null };
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [inactive] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', active: true } as never)
      .mockResolvedValueOnce({ users: [{ ...inactive, active: true }] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Reactivar luis' }));

    const row = await screen.findByRole('row', { name: /luis Empleado Activo/ });
    expect(within(row).getByRole('button', { name: 'Desactivar luis' })).toBeInTheDocument();
    expect(within(row).getByRole('button', { name: 'Eliminar luis' })).toBeInTheDocument();
    expect(within(row).queryByRole('button', { name: 'Reactivar luis' })).not.toBeInTheDocument();
    expect(await screen.findByRole('status')).toHaveTextContent('La cuenta de luis se reactivó.');
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', { kind: 'user_reactivate_employee', payload: { user_id: 'employee-1' } });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('cancelar la eliminación no muta; confirmar la elimina y refresca la lista', async () => {
    const active = { id: 'employee-1', username: 'luis', role: 'Empleado', active: true, deleted_at: null };
    confirmMock.mockReset().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [active] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', active: false, deleted_at: '2026-09-24 10:00:00' } as never)
      .mockResolvedValueOnce({ users: [{ ...active, active: false, deleted_at: '2026-09-24 10:00:00' }] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Eliminar luis' }));
    expect(confirmMock).toHaveBeenCalledWith(expect.stringMatching(/irreversible.*históricas/), { title: 'Eliminar empleado', kind: 'warning' });
    expect(invokeMock).not.toHaveBeenCalledWith('action', expect.objectContaining({ kind: 'user_delete_employee' }));
    expect(screen.getByRole('row', { name: /luis Empleado Activo/ })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Eliminar luis' }));
    const row = await screen.findByRole('row', { name: /luis Empleado Eliminado/ });
    expect(within(row).queryByRole('button')).not.toBeInTheDocument();
    expect(await screen.findByRole('status')).toHaveTextContent('La cuenta de luis se eliminó.');
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', { kind: 'user_delete_employee', payload: { user_id: 'employee-1' } });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('muestra errores de reactivación, confirmación y eliminación sin ocultar la cuenta', async () => {
    confirmMock.mockReset().mockRejectedValueOnce(new Error('diálogo no disponible')).mockResolvedValueOnce(true);
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: false, deleted_at: null }] } as never)
      .mockRejectedValueOnce(new Error('reactivación rechazada'))
      .mockRejectedValueOnce(new Error('eliminación rechazada'));

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Reactivar luis' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo reactivar la cuenta');
    await user.click(screen.getByRole('button', { name: 'Eliminar luis' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo confirmar la eliminación');
    expect(invokeMock).not.toHaveBeenCalledWith('action', expect.objectContaining({ kind: 'user_delete_employee' }));
    await user.click(screen.getByRole('button', { name: 'Eliminar luis' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo eliminar la cuenta');
    expect(screen.getByRole('row', { name: /luis Empleado Inactivo/ })).toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_delete_employee', payload: { user_id: 'employee-1' } });
  });

  it('cambia la contraseña de un empleado activo, limpia el campo y recarga usuarios', async () => {
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: true }] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', ok: true } as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: true }] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Cambiar contraseña' }));
    await user.type(screen.getByLabelText('Contraseña nueva'), 'nueva-clave-empleado-321');
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));

    expect(await screen.findByText('La contraseña de luis se actualizó.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Contraseña nueva')).not.toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', {
      kind: 'user_set_employee_password',
      payload: { user_id: 'employee-1', password: 'nueva-clave-empleado-321' },
    });
    const passwordPayload = invokeMock.mock.calls[4][1]?.payload;
    expect(Object.keys(passwordPayload || {}).sort()).toEqual(['password', 'user_id']);
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('muestra el error de cambio de contraseña y limpia el campo tras el intento', async () => {
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [{ id: 'employee-1', username: 'luis', role: 'Empleado', active: true }] } as never)
      .mockRejectedValueOnce(new Error('No existe un Empleado activo con ese ID'));

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Cambiar contraseña' }));
    await user.type(screen.getByLabelText('Contraseña nueva'), 'nueva-clave-empleado-321');
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('La cuenta ya no está activa');
    expect(screen.getByLabelText('Contraseña nueva')).toHaveValue('');
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', {
      kind: 'user_set_employee_password',
      payload: { user_id: 'employee-1', password: 'nueva-clave-empleado-321' },
    });
  });

  it('password_length: reset de Empleado valida caracteres Unicode y bytes antes de invocar', async () => {
    const employee = { id: 'employee-1', username: 'luis', role: 'Empleado', active: true };
    invokeMock.mockReset()
      .mockResolvedValueOnce({ needs_bootstrap: false, authenticated: true, user: { id: 'admin-1', username: 'ana', role: 'Admin' } } as never)
      .mockResolvedValueOnce({ configured: true } as never)
      .mockResolvedValueOnce(snapshot as never)
      .mockResolvedValueOnce({ users: [employee] } as never)
      .mockResolvedValueOnce({ id: 'employee-1', ok: true } as never)
      .mockResolvedValueOnce({ users: [employee] } as never);

    const user = userEvent.setup();
    render(<App />);
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await user.click(await screen.findByRole('button', { name: 'Cambiar contraseña' }));
    const password = screen.getByLabelText('Contraseña nueva');
    fireEvent.change(password, { target: { value: '猫'.repeat(7) } });
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('al menos 8 caracteres');
    expect(invokeMock).toHaveBeenCalledTimes(4);
    fireEvent.change(password, { target: { value: '😀'.repeat(257) } });
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));
    expect(screen.getByRole('alert')).toHaveTextContent('como máximo 1024 bytes');
    expect(invokeMock).toHaveBeenCalledTimes(4);
    fireEvent.change(password, { target: { value: '猫'.repeat(8) } });
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));
    expect(await screen.findByText('La contraseña de luis se actualizó.')).toBeInTheDocument();
    expect(invokeMock).toHaveBeenNthCalledWith(5, 'action', { kind: 'user_set_employee_password', payload: { user_id: 'employee-1', password: '猫'.repeat(8) } });
    expect(invokeMock).toHaveBeenNthCalledWith(6, 'action', { kind: 'user_list', payload: {} });
  });

  it('recorre alta inicial, gestión Admin, sesión limitada de Empleado, cambio de contraseña y desactivación', async () => {
    type MockUser = { id: string; username: string; role: 'Admin' | 'Empleado'; active: boolean; password: string };
    const accounts: MockUser[] = [];
    let signedIn: MockUser | null = null;
    const employeeSnapshot = {
      products: [],
      config: { shop_name: 'Tienda de prueba', currency: 'EUR', quantity_decimals: 3 },
      active_shift: null,
    };
    confirmMock.mockReset().mockResolvedValue(true);
    invokeMock.mockReset().mockImplementation(async (_command, args) => {
      const { kind, payload = {} } = args as { kind: string; payload?: Record<string, string> };
      switch (kind) {
        case 'auth_status':
          return { needs_bootstrap: accounts.length === 0, authenticated: signedIn !== null,
            user: signedIn ? { id: signedIn.id, username: signedIn.username, role: signedIn.role } : null } as never;
        case 'admin_recovery_status':
          return { configured: true } as never;
        case 'admin_bootstrap': {
          if (accounts.length !== 0) throw new Error('Ya existe una cuenta');
          accounts.push({ id: 'admin-1', username: payload.username!, role: 'Admin', active: true, password: payload.password! });
          return undefined as never;
        }
        case 'auth_login': {
          const found = accounts.find(account => account.username === payload.username && account.active && account.password === payload.password);
          if (!found) throw new Error('Credenciales inválidas');
          signedIn = found;
          return undefined as never;
        }
        case 'auth_logout':
          signedIn = null;
          return undefined as never;
        case 'snapshot':
          return (signedIn?.role === 'Admin' ? snapshot : employeeSnapshot) as never;
        case 'user_list':
          return { users: accounts.map(({ id, username, role, active }) => ({ id, username, role, active })) } as never;
        case 'user_create_employee': {
          const employee = { id: 'employee-1', username: payload.username!, role: 'Empleado' as const,
            active: true, password: payload.password! };
          accounts.push(employee);
          return { id: employee.id, username: employee.username, role: employee.role, active: employee.active } as never;
        }
        case 'user_set_employee_password': {
          const employee = accounts.find(account => account.id === payload.user_id && account.role === 'Empleado' && account.active);
          if (!employee) throw new Error('No existe un Empleado activo');
          employee.password = payload.password!;
          return { id: employee.id, ok: true } as never;
        }
        case 'user_deactivate_employee': {
          const employee = accounts.find(account => account.id === payload.user_id && account.role === 'Empleado' && account.active);
          if (!employee) throw new Error('No existe un Empleado activo');
          employee.active = false;
          return { id: employee.id, active: false } as never;
        }
        case 'sales_history':
          return { sales: [], sale_lines: [], total: 0 } as never;
        default:
          throw new Error(`Acción no simulada: ${kind}`);
      }
    });

    const user = userEvent.setup();
    render(<App />);

    await screen.findByRole('heading', { name: 'Crea el primer administrador' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'admin');
    await user.type(screen.getByLabelText('Contraseña'), 'admin-password-123');
    await user.type(screen.getByLabelText('Repite la contraseña'), 'admin-password-123');
    await user.click(screen.getByRole('button', { name: 'Crear administrador y entrar' }));
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByRole('row', { name: /admin Admin Activo/ });

    await user.type(screen.getByLabelText('Nombre de acceso'), 'empleado');
    await user.type(screen.getByLabelText('Contraseña'), 'employee-password-123');
    await user.click(screen.getByRole('button', { name: 'Crear empleado' }));
    expect(await screen.findByRole('row', { name: /empleado Empleado Activo/ })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Cerrar sesión' }));
    await screen.findByRole('heading', { name: 'Inicia sesión' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'empleado');
    await user.type(screen.getByLabelText('Contraseña'), 'employee-password-123');
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    expect(await screen.findByRole('heading', { name: 'Inicio' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Productos' }));
    expect(await screen.findByRole('heading', { name: /Catálogo/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Ventas' }));
    expect(await screen.findByRole('heading', { name: 'Registrar una venta' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Usuarios' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Cerrar sesión' }));
    await screen.findByRole('heading', { name: 'Inicia sesión' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'admin');
    await user.type(screen.getByLabelText('Contraseña'), 'admin-password-123');
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    await user.click(await screen.findByRole('button', { name: 'Usuarios' }));
    await screen.findByRole('row', { name: /empleado Empleado Activo/ });

    await user.click(screen.getByRole('button', { name: 'Cambiar contraseña' }));
    await user.type(screen.getByLabelText('Contraseña nueva'), 'employee-new-password-123');
    await user.click(screen.getByRole('button', { name: 'Guardar contraseña' }));
    expect(await screen.findByText('La contraseña de empleado se actualizó.')).toBeInTheDocument();
    expect(accounts[1].password).toBe('employee-new-password-123');

    await user.click(screen.getByRole('button', { name: 'Desactivar empleado' }));
    expect(await screen.findByRole('row', { name: /empleado Empleado Inactivo/ })).toBeInTheDocument();
    expect(accounts[1].active).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Cerrar sesión' }));
    await screen.findByRole('heading', { name: 'Inicia sesión' });
    await user.type(screen.getByLabelText('Nombre de acceso'), 'empleado');
    await user.type(screen.getByLabelText('Contraseña'), 'employee-new-password-123');
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('No se pudo iniciar sesión');
    expect(screen.getByRole('heading', { name: 'Inicia sesión' })).toBeInTheDocument();
  });
});
