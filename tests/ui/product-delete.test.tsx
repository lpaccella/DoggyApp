import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { confirm } from '@tauri-apps/plugin-dialog';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { App } from '../../src/main';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), confirm: vi.fn(), save: vi.fn() }));

const invokeMock=vi.mocked(invoke);
const confirmMock=vi.mocked(confirm);
const suppliers=[{id:'a',name:'Proveedor A'},{id:'b',name:'Proveedor B'}];
const originalProducts=Array.from({length:55},(_,index)=>{
 const number=index+1;
 return {id:`product-${number}`,name:`Producto ${String(number).padStart(3,'0')}`,code:`P-${String(number).padStart(3,'0')}`,barcode:'',category:number<=30||number>50?'Alimento':'Arena',supplier_id:number<=30?'a':number<=50?'b':null,price:1000,cash_price:null,special_price:null,cost:400,stock:1000,unit:'unidad',active:1};
});
let products=originalProducts;
let previewError:string|null;
let confirmError:string|null;
let blocked:Record<string,string>;
let delayedPreview:Promise<unknown>|null;
const snapshot=()=>({products,suppliers,inventory_capital:'0',movements:[],sales:[],sale_lines:[],returns:[],cash_sessions:[],cash_movements:[],imports:[],config:{shop_name:'Tienda',currency:'EUR',quantity_decimals:3},backup_destination:null,last_backup:null,backup_error:null,data_path:'',attachments:[]});
const catalog=()=>screen.getByRole('region',{name:'Catálogo de productos'});
const checkbox=(number:number)=>within(catalog()).getByRole('checkbox',{name:`Seleccionar Producto ${String(number).padStart(3,'0')} (P-${String(number).padStart(3,'0')})`});

beforeEach(()=>{
 products=[...originalProducts];
 previewError=null;
 confirmError=null;
 blocked={};
 delayedPreview=null;
 vi.stubGlobal('scrollTo',vi.fn());
 confirmMock.mockReset().mockResolvedValue(true);
 invokeMock.mockReset().mockImplementation(async (_command,args)=>{
  const {kind,payload}=args as {kind:string;payload:{product_ids?:string[]}};
  if(kind==='auth_status')return {needs_bootstrap:false,authenticated:true,user:{id:'owner',username:'owner',role:'Admin'}} as never;
  if(kind==='admin_recovery_status')return {configured:true} as never;
  if(kind==='snapshot')return snapshot() as never;
  if(kind==='product_delete_preview'){
   if(previewError)throw new Error(previewError);
   if(delayedPreview)return await delayedPreview as never;
   return {items:(payload.product_ids||[]).map(id=>{
    const product=products.find(item=>item.id===id)!;
    return {product_id:id,name:product.name,code:product.code,eligible:!blocked[id],block_reason:blocked[id]||null};
   })} as never;
  }
  if(kind==='product_delete_confirm'){
   if(confirmError)throw new Error(confirmError);
   products=products.filter(product=>!payload.product_ids?.includes(product.id));
   return {kind,product_ids:payload.product_ids,deleted:payload.product_ids?.length} as never;
  }
  throw new Error(`Unexpected operation: ${kind}`);
 });
});
afterEach(()=>{cleanup();vi.unstubAllGlobals();});
const calls=(kind:string)=>invokeMock.mock.calls.filter(([,args])=>(args as {kind:string}).kind===kind);

async function openCatalog(){
 const actor=userEvent.setup();
 render(<App/>);
 await actor.click(await screen.findByRole('button',{name:'Productos'}));
 return actor;
}

it('combina texto, categoría y proveedor y conserva la selección individual al cambiar filtros',async()=>{
 const actor=await openCatalog();
 const section=catalog();
 await actor.selectOptions(within(section).getByLabelText('Categoría del catálogo'),'Alimento');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'a');
 await actor.type(within(section).getByLabelText('Buscar productos'),'P-001');
 expect(section).toHaveTextContent('1 coincidencia · 0 seleccionados en total');
 await actor.click(checkbox(1));
 expect(checkbox(1)).toBeChecked();
 await actor.clear(within(section).getByLabelText('Buscar productos'));
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'b');
 expect(section).toHaveTextContent('0 coincidencias · 1 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Categoría del catálogo'),'Arena');
 expect(section).toHaveTextContent('20 coincidencias · 1 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'__none__');
 expect(section).toHaveTextContent('0 coincidencias · 1 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Categoría del catálogo'),'Alimento');
 expect(section).toHaveTextContent('5 coincidencias · 1 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'a');
 expect(checkbox(1)).toBeChecked();
});

it('selecciona todos los resultados filtrados, incluidas las páginas no visibles',async()=>{
 const actor=await openCatalog();
 const section=catalog();
 await actor.selectOptions(within(section).getByLabelText('Categoría del catálogo'),'Alimento');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'a');
 expect(section).toHaveTextContent('Página 1 de 2 · 30 resultados');
 await actor.click(within(section).getByRole('button',{name:'Seleccionar resultados'}));
 expect(section).toHaveTextContent('30 coincidencias · 30 seleccionados en total');
 expect(checkbox(1)).toBeChecked();
 await actor.click(within(section).getByRole('button',{name:'Siguiente'}));
 expect(checkbox(30)).toBeChecked();
 await actor.click(checkbox(30));
 expect(section).toHaveTextContent('30 coincidencias · 29 seleccionados en total');
 await actor.click(within(section).getByRole('button',{name:'Anterior'}));
 expect(checkbox(1)).toBeChecked();
 await actor.click(within(section).getByRole('button',{name:'Seleccionar resultados'}));
 await actor.click(within(section).getByRole('button',{name:'Siguiente'}));
 expect(checkbox(30)).toBeChecked();
 expect(section).toHaveTextContent('30 coincidencias · 30 seleccionados en total');
});

it('conserva selecciones entre páginas y quita la selección completa con filtros activos',async()=>{
 const actor=await openCatalog();
 const section=catalog();
 await actor.click(checkbox(1));
 await actor.click(within(section).getByRole('button',{name:'Siguiente'}));
 await actor.click(checkbox(26));
 await actor.click(within(section).getByRole('button',{name:'Siguiente'}));
 await actor.click(checkbox(55));
 expect(section).toHaveTextContent('55 coincidencias · 3 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'b');
 expect(section).toHaveTextContent('20 coincidencias · 3 seleccionados en total');
 await actor.click(within(section).getByRole('button',{name:'Quitar selección'}));
 expect(section).toHaveTextContent('20 coincidencias · 0 seleccionados en total');
 await actor.selectOptions(within(section).getByLabelText('Proveedor del catálogo'),'');
 expect(checkbox(1)).not.toBeChecked();
 await actor.click(within(section).getByRole('button',{name:'Siguiente'}));
 expect(checkbox(26)).not.toBeChecked();
 expect(invokeMock.mock.calls.some(([,args])=>String((args as {kind:string}).kind).startsWith('product_delete'))).toBe(false);
});

it('muestra elegibles y motivos devueltos por Rust sin ofrecer borrar una selección bloqueada',async()=>{
 blocked={'product-2':'sale','product-3':'movement'};
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(checkbox(2));
 await actor.click(checkbox(3));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 const preview=await within(catalog()).findByRole('region',{name:'Vista previa del borrado'});
 expect(preview).toHaveTextContent('No se borrará ningún producto de esta selección. 1 elegible y 2 bloqueados.');
 expect(preview).toHaveTextContent('Producto 002 (P-002): Tiene ventas');
 expect(preview).toHaveTextContent('Producto 003 (P-003): Tiene movimientos de inventario');
 expect(within(preview).queryByRole('button',{name:/Borrar definitivamente/})).not.toBeInTheDocument();
 expect(calls('product_delete_preview')[0][1]).toEqual({kind:'product_delete_preview',payload:{product_ids:['product-1','product-2','product-3']}});
 expect(calls('product_delete_confirm')).toHaveLength(0);
});

it('pide confirmación explícita, refresca el catálogo y limpia la selección tras el éxito',async()=>{
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(checkbox(2));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 const preview=await within(catalog()).findByRole('region',{name:'Vista previa del borrado'});
 expect(preview).toHaveTextContent('Se borrarán 2 productos.');
 const snapshotsBefore=calls('snapshot').length;
 await actor.click(within(preview).getByRole('button',{name:'Borrar definitivamente 2 productos'}));
 await waitFor(()=>expect(calls('product_delete_confirm')).toHaveLength(1));
 expect(confirmMock).toHaveBeenCalledWith('¿Borrar definitivamente 2 productos? Esta acción no se puede deshacer.',{title:'Confirmar borrado de productos',kind:'warning'});
 expect((calls('product_delete_confirm')[0][1] as {payload:Record<string,unknown>}).payload).toEqual({product_ids:['product-1','product-2'],request_key:expect.any(String)});
 await waitFor(()=>expect(calls('snapshot').length).toBeGreaterThan(snapshotsBefore));
 expect(catalog()).toHaveTextContent('53 coincidencias · 0 seleccionados en total');
 expect(within(catalog()).queryByText('Producto 001')).not.toBeInTheDocument();
 expect(within(catalog()).queryByText('Producto 002')).not.toBeInTheDocument();
 expect(screen.getByText('Productos borrados.')).toBeInTheDocument();
});

it('al cancelar la confirmación invalida la vista previa y conserva la selección',async()=>{
 confirmMock.mockResolvedValueOnce(false);
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 const preview=await within(catalog()).findByRole('region',{name:'Vista previa del borrado'});
 await actor.click(within(preview).getByRole('button',{name:'Borrar definitivamente 1 producto'}));
 expect(within(catalog()).queryByRole('region',{name:'Vista previa del borrado'})).not.toBeInTheDocument();
 expect(checkbox(1)).toBeChecked();
 expect(calls('product_delete_confirm')).toHaveLength(0);
});

it('muestra errores del backend y exige una nueva vista previa tras un rechazo de confirmación',async()=>{
 previewError='Error al consultar el historial';
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 expect(await within(catalog()).findByRole('alert')).toHaveTextContent('Error al consultar el historial');
 previewError=null;
 confirmError='Producto no elegible: product-1 (movement)';
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 const preview=await within(catalog()).findByRole('region',{name:'Vista previa del borrado'});
 await actor.click(within(preview).getByRole('button',{name:'Borrar definitivamente 1 producto'}));
 expect(await screen.findByRole('alert')).toHaveTextContent(confirmError);
 expect(within(catalog()).queryByRole('region',{name:'Vista previa del borrado'})).not.toBeInTheDocument();
 expect(checkbox(1)).toBeChecked();
 expect(within(catalog()).getByRole('button',{name:'Revisar borrado'})).toBeEnabled();
 expect(calls('product_delete_confirm')).toHaveLength(1);
});

it('invalida una vista previa caducada si cambia la selección durante la confirmación',async()=>{
 let resolveConfirm!:(answer:boolean)=>void;
 confirmMock.mockImplementationOnce(()=>new Promise<boolean>(resolve=>{resolveConfirm=resolve;}));
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 const preview=await within(catalog()).findByRole('region',{name:'Vista previa del borrado'});
 await actor.click(within(preview).getByRole('button',{name:'Borrar definitivamente 1 producto'}));
 await actor.click(checkbox(2));
 expect(within(catalog()).queryByRole('region',{name:'Vista previa del borrado'})).not.toBeInTheDocument();
 await act(async()=>{resolveConfirm(true);});
 expect(calls('product_delete_confirm')).toHaveLength(0);
 expect(catalog()).toHaveTextContent('55 coincidencias · 2 seleccionados en total');
});

it('ignora una respuesta de vista previa que llega después de cambiar la selección',async()=>{
 let resolvePreview!:(value:unknown)=>void;
 delayedPreview=new Promise(resolve=>{resolvePreview=resolve;});
 const actor=await openCatalog();
 await actor.click(checkbox(1));
 await actor.click(within(catalog()).getByRole('button',{name:'Revisar borrado'}));
 await actor.click(checkbox(2));
 await act(async()=>{resolvePreview({items:[{product_id:'product-1',name:'Producto 001',code:'P-001',eligible:true,block_reason:null}]});});
 expect(within(catalog()).queryByRole('region',{name:'Vista previa del borrado'})).not.toBeInTheDocument();
 expect(catalog()).toHaveTextContent('55 coincidencias · 2 seleccionados en total');
 expect(calls('product_delete_confirm')).toHaveLength(0);
});
