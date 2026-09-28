import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, expect, it, vi } from 'vitest';
import { CatalogPrintView } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
const call = vi.mocked(invoke);
afterEach(() => { cleanup(); call.mockReset(); vi.restoreAllMocks(); });

it('imprime exactamente los activos filtrados y omite costes y controles', async () => {
  call.mockResolvedValueOnce(undefined as never);
  const products = [
    { id: 'a', active: 1, name: 'Alimento con un nombre especialmente largo para probar el ajuste de línea', code: 'ALI-1', barcode: '00123', category: 'Alimentos', price: 12345, cash_price: null, special_price: 11999, cost: 9000 },
    { id: 'b', active: 1, name: 'Correa', code: 'ACC-2', barcode: null, category: 'Accesorios', price: 2500, cash_price: 2000, special_price: null, cost: 1000 },
    { id: 'c', active: 0, name: 'Producto inactivo', code: 'INA-3', barcode: '00123', category: 'Alimentos', price: 3000, cost: 1000 },
  ];
  render(<CatalogPrintView products={products} shopName="Tienda de prueba" currency="EUR" />);
  const report = screen.getByRole('article', { name: 'Reporte de catálogo activo' });
  const summary = report.querySelector('.catalog-print-summary');
  expect(screen.getByText('2 productos', { selector: '.print-count' })).toBeInTheDocument();
  expect(within(report).getByText('Tienda de prueba')).toBeInTheDocument();
  expect(summary).toHaveTextContent('2 productos');
  expect(within(report).queryByText('Producto inactivo')).not.toBeInTheDocument();
  expect(within(report).getByText('Efectivo: 123,45 EUR')).toBeInTheDocument();
  expect(within(report).getByText('Especial: 119,99 EUR')).toBeInTheDocument();
  expect(within(report).queryByText(/coste/i)).not.toBeInTheDocument();
  expect(within(report).queryByRole('button')).not.toBeInTheDocument();

  fireEvent.change(screen.getByLabelText('Buscar en catálogo imprimible'), { target: { value: '00123' } });
  fireEvent.change(screen.getByLabelText('Categoría del catálogo imprimible'), { target: { value: 'Alimentos' } });
  expect(screen.getByText('1 producto', { selector: '.print-count' })).toBeInTheDocument();
  expect(summary).toHaveTextContent('1 producto');
  expect(summary).toHaveTextContent('Búsqueda: 00123');
  expect(summary).toHaveTextContent('Categoría: Alimentos');
  expect(within(report).queryByText('Correa')).not.toBeInTheDocument();
  await userEvent.setup().click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  expect(call).toHaveBeenCalledWith('print_report');
});

it('muestra el error si no se puede abrir el diálogo nativo', async () => {
  call.mockRejectedValueOnce('Impresión no disponible');
  render(<CatalogPrintView products={[]} shopName="Tienda" currency="EUR" />);
  await userEvent.setup().click(screen.getByRole('button', { name: 'Imprimir / Guardar como PDF' }));
  expect(await screen.findByRole('alert')).toHaveTextContent('Impresión no disponible');
});
