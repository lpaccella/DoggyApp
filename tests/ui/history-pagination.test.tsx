import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));

const invokeMock=vi.mocked(invoke);
const movements=Array.from({length:56},(_,index)=>({
  id:`stock-${index+1}`,product_id:'product',name:'Alimento',kind:'entrada',reason:`Movimiento ${String(index+1).padStart(3,'0')}`,
  quantity:1000,created_at:new Date(Date.UTC(2026,8,30,12,0)-index*60_000).toISOString().slice(0,19).replace('T',' '),
}));
const sessions=Array.from({length:12},(_,index)=>{
  const day=String(index+1).padStart(2,'0');
  return (['tarde','manana'] as const).map(shift=>({
    id:`cash-${index+1}-${shift}`,business_date:`2026-09-${day}`,shift,
    opened_at:`2026-09-${day} ${shift==='manana'?'08':'14'}:00:00`,
    closed_at:`2026-09-${day} ${shift==='manana'?'12':'18'}:00:00`,
    opening:1000,expected:1100,counted:1100,live_expected:1100,
  }));
}).flat();
const cashMovements=sessions.map(session=>({
  id:`movement-${session.id}`,session_id:session.id,kind:'entrada',amount:100,
  created_at:`${session.business_date} ${session.shift==='manana'?'09':'15'}:00:00`,
  reason:`${session.shift==='manana'?'Mañana':'Tarde'} día ${Number(session.business_date.slice(-2))}`,
}));
const snapshot=()=>({products:[],inventory_capital:'0',movements,sales:[],sale_lines:[],returns:[],cash_sessions:sessions,cash_movements:cashMovements,suppliers:[],imports:[],config:{shop_name:'Tienda',currency:'EUR',quantity_decimals:3},backup_destination:null,last_backup:null,backup_error:null,data_path:'',attachments:[]});

beforeEach(()=>{
  vi.stubGlobal('scrollTo',vi.fn());
  invokeMock.mockReset().mockImplementation(async (_command,args)=>{
    const {kind} = args as {kind:string};
    if(kind==='auth_status')return {needs_bootstrap:false,authenticated:true,user:{id:'owner',username:'owner',role:'Admin'}} as never;
    if(kind==='admin_recovery_status')return {configured:true} as never;
    if(kind==='snapshot')return snapshot() as never;
    throw new Error(`Unexpected operation: ${kind}`);
  });
});
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it('pagina los movimientos cargados sin cambiar su orden ni omitir filas',async()=>{
  const actor=userEvent.setup();
  render(<App/>);
  await actor.click(await screen.findByRole('button',{name:'Inventario'}));
  const history=screen.getByRole('region',{name:'Historial de inventario'});
  const reasons=()=>Array.from(history.querySelectorAll('tbody tr')).map(row=>row.querySelector('td:last-child')?.textContent);
  const seen:(string|null|undefined)[]=[];
  for(const [index,size] of [25,25,6].entries()){
    expect(history).toHaveTextContent(`Página ${index+1} de 3 · 56 movimientos cargados del snapshot`);
    expect(reasons()).toHaveLength(size);
    seen.push(...reasons());
    if(index<2)await actor.click(within(history).getByRole('button',{name:'Siguiente'}));
  }
  expect(seen).toEqual(movements.map(movement=>movement.reason));
  expect(new Set(seen).size).toBe(56);
  expect(within(history).getByRole('button',{name:'Siguiente'})).toBeDisabled();
  await actor.selectOptions(within(history).getByLabelText('Movimientos por página'),'50');
  expect(history).toHaveTextContent('Página 1 de 2 · 56 movimientos cargados del snapshot');
  expect(reasons()).toEqual(movements.slice(0,50).map(movement=>movement.reason));
  await actor.click(within(history).getByRole('button',{name:'Siguiente'}));
  expect(reasons()).toEqual(movements.slice(50).map(movement=>movement.reason));
});

it('pagina días completos de caja en orden descendente y mantiene mañana y tarde agrupadas',async()=>{
  const actor=userEvent.setup();
  render(<App/>);
  await actor.click(await screen.findByRole('button',{name:'Caja'}));
  const history=screen.getByRole('region',{name:'Historial de caja'});
  const days=()=>Array.from(history.querySelectorAll('.cash-day'));
  const morningNumbers=()=>days().map(day=>Number(within(day as HTMLElement).getByText(/Mañana día/).textContent?.split(' ').at(-1)));
  const seen:number[]=[];
  for(const [index,size] of [5,5,2].entries()){
    expect(history).toHaveTextContent(`Página ${index+1} de 3 · 12 días cargados del snapshot`);
    expect(days()).toHaveLength(size);
    seen.push(...morningNumbers());
    for(const day of days()){
      const headings=Array.from(day.querySelectorAll('.cash-shift h4')).map(heading=>heading.textContent);
      expect(headings).toEqual(['Mañana','Tarde']);
      const number=Number(within(day as HTMLElement).getByText(/Mañana día/).textContent?.split(' ').at(-1));
      expect(within(day as HTMLElement).getByText(`Tarde día ${number}`)).toBeInTheDocument();
      for(const shift of day.querySelectorAll('.cash-shift')){
        expect(Array.from(shift.querySelectorAll('tbody tr td:first-child')).map(cell=>cell.textContent)).toEqual(['Apertura','Entrada','Cierre']);
      }
    }
    if(index<2)await actor.click(within(history).getByRole('button',{name:'Siguiente'}));
  }
  expect(seen).toEqual([12,11,10,9,8,7,6,5,4,3,2,1]);
  expect(new Set(seen).size).toBe(12);
  await actor.selectOptions(within(history).getByLabelText('Días por página'),'10');
  expect(history).toHaveTextContent('Página 1 de 2 · 12 días cargados del snapshot');
  expect(morningNumbers()).toEqual([12,11,10,9,8,7,6,5,4,3]);
  await actor.click(within(history).getByRole('button',{name:'Siguiente'}));
  expect(morningNumbers()).toEqual([2,1]);
});
