import React, { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { open, confirm, save } from '@tauri-apps/plugin-dialog';
import './style.css';
type Row = Record<string, any>;
type CashSessionRow=Row&{id:string;business_date:string;shift:'manana'|'tarde';opened_at:string;opening:number;closed_at:string|null;expected:number|null;counted:number|null;live_expected:number};
type CashMovementRow=Row&{id:string;session_id:string;created_at:string;amount:number;kind:string;reason:string};
type BackupMode = 'disabled'|'every_24_hours'|'after_evening_shift';
type AfternoonBackupStatus = {session_id:string;business_date:string;backed_up:boolean}|null;
type Snapshot = {products:Row[];inventory_capital:string;movements:Row[];sales:Row[];sale_lines:Row[];returns:Row[];cash_sessions:CashSessionRow[];cash_movements:CashMovementRow[];suppliers:Row[];imports:Row[];config:Row;backup_destination:string|null;backup_mode:BackupMode;afternoon_backup?:AfternoonBackupStatus;last_backup:string|null;backup_error:string|null;data_path:string;attachments:string[]};
type EmployeeSnapshot = {products:Row[];quick_product_ids:string[];suppliers:{id:string;name:string}[];config:{shop_name:string;currency:string;quantity_decimals:number};active_shift:{business_date:string;shift:string;opened_at:string}|null};
type CashStatus = {business_date:string;shift:string;opening:number;expected:number}|null;
type SessionUser = {id:string;username:string;role:'Admin'|'Empleado'};
type AuthStatus = {needs_bootstrap:boolean;authenticated:boolean;user:SessionUser|null};
type TelegramStatus = {enabled:boolean;chat_id:string|null;token_configured:boolean};
type SessionView = {user:SessionUser;snapshot:Snapshot|EmployeeSnapshot};
type StatisticsPeriod={start:string;end_exclusive:string;shift?:string|null;net_sales_cents:string;net_profit_cents:string|null;profit_complete:boolean;unknown_cost_lines:number};
type Statistics={daily:StatisticsPeriod[];weekly:StatisticsPeriod[];monthly:StatisticsPeriod[];semesters:StatisticsPeriod[];yearly:StatisticsPeriod[]};
type ProductStatistic={product_id:string;code:string;name:string;unit:string;active:boolean;sold_quantity:string;returned_quantity:string};
type ProductStatistics={from_date:string;to_date:string;sold:ProductStatistic[];without_sales:ProductStatistic[]};
type PercentagePreview={product_id:string;field:string;percentage:string;direction:'increase'|'decrease';original_cents:number;new_cents:number;currency:string};
type BatchPercentagePreview={field:'cost'|'price'|'cash_price';direction:'increase'|'decrease';percentage:string;currency:string;items:{product_id:string;name:string;code:string;original_cents:number;new_cents:number}[]};
type ProductDeletePreview={items:{product_id:string;name:string;code:string;eligible:boolean;block_reason:string|null}[]};
type SalesHistory={sales:Row[];sale_lines:Row[];returns?:Row[];return_lines?:Row[];total:number};
type StockHistoryReport={from_date:string;to_date:string;total:number;movements:Row[]};
type SalesPrintReport={from_date:string;to_date:string;total:number;total_lines:number;total_returns:number;total_return_lines:number;sales:Row[];sale_lines:Row[];returns:Row[];return_lines:Row[]};
const pages = ['Inicio','Caja','Ventas','Envíos','Productos','Inventario','Proveedores','Estadísticas','Importar Excel','Usuarios','Copias y ajustes'];
const exact=(n:number,d=2)=>{const sign=n<0?'-':'';const s=Math.abs(n).toString().padStart(d+1,'0');return sign+s.slice(0,-d)+','+s.slice(-d);};
const exactMoney=(cents:string,currency:string)=>{const n=BigInt(cents),absolute=n<0n?-n:n;return `${n<0n?'-':''}${absolute/100n},${(absolute%100n).toString().padStart(2,'0')}${currency?' '+currency:''}`;};
const quantity=(n:number)=>exact(n,3).replace(/,?0+$/,'').replace(/,$/,'')||'0';
const reportQuantity=(stored:string)=>{const n=BigInt(stored);const whole=n/1000n;const fraction=(n%1000n).toString().padStart(3,'0').replace(/0+$/,'');return fraction?`${whole},${fraction}`:whole.toString();};
const inputQty=(n:number)=>exact(n,3);
const businessDate=()=>{const now=new Date();return `${now.getFullYear()}-${String(now.getMonth()+1).padStart(2,'0')}-${String(now.getDate()).padStart(2,'0')}`;};
const shiftLabel=(shift:string)=>shift==='manana'?'Mañana':'Tarde';
const businessLabels:Record<string,string>={
 efectivo:'Efectivo', transferencia:'Transferencia', tarjeta_debito:'Tarjeta de débito', tarjeta_credito:'Tarjeta de crédito',
 venta:'Venta', entrada:'Entrada', salida:'Salida', ajuste:'Ajuste', devolución:'Devolución',
 recepcion_proveedor:'Recepción de proveedor', reversion_devolucion:'Reversión de devolución',
};
const businessLabel=(value:string)=>businessLabels[value]||value.replaceAll('_',' ').replace(/^./,letter=>letter.toLocaleUpperCase('es-ES'));

const date=(s:string)=>new Date(s.includes('T')?s:s.replace(' ','T')+'Z').toLocaleString('es-ES',{dateStyle:'short',timeStyle:'short'});
const newPasswordError=(password:string)=>Array.from(password).length<8||new TextEncoder().encode(password).length>1024||password.trim().length===0?'La contraseña debe tener al menos 8 caracteres y como máximo 1024 bytes.':null;
const utcBoundary=(day:string,nextDay=false)=>{if(!day)return '';const [year,month,date]=day.split('-').map(Number);return new Date(year,month-1,date+(nextDay?1:0)).toISOString().slice(0,19).replace('T',' ');};
function fixed(s:string,scale:number):bigint|null{if(!/^\d+(,\d*)?$/.test(s))return null;const [a,b='']=s.split(',');if(b.length>scale)return null;return BigInt(a)*10n**BigInt(scale)+BigInt(b.padEnd(scale,'0'));}
function Paw(){return <svg width="36" height="36" viewBox="0 0 48 48" fill="currentColor" aria-hidden="true"><ellipse cx="13" cy="17" rx="5" ry="7" transform="rotate(-25 13 17)"/><ellipse cx="24" cy="12" rx="5" ry="7"/><ellipse cx="35" cy="17" rx="5" ry="7" transform="rotate(25 35 17)"/><path d="M13 34c0-7 7-14 11-14s11 7 11 14c0 8-7 4-11 4s-11 4-11-4Z"/></svg>}
function Beagle(){
 return <span className="beagle-mark" aria-hidden="true"><img src={new URL('./assets/vito-illustration.png',import.meta.url).href} alt="" width="1280" height="1280" draggable={false}/></span>;
}
function NavIcon({page}:{page:string}){
 const icons:Record<string,React.ReactNode>={
  Inicio:<><path d="m3 10 9-7 9 7M5 9v11h14V9"/><path d="M9 20v-7h6v7"/></>,
  Productos:<><path d="m12 3 9 5-9 5-9-5 9-5Z"/><path d="M3 8v9l9 5 9-5V8M12 13v9M7.5 5.5l9 5"/></>,
  Inventario:<><path d="M4 7h15m-4-4 4 4-4 4M20 17H5m4-4-4 4 4 4"/></>,
  Ventas:<><path d="M6 3h12v18l-3-2-3 2-3-2-3 2V3Z"/><path d="M9 7h6M9 11h6M9 15h3"/></>,
  Envíos:<><path d="M3 7h11v10H3zM14 10h4l3 3v4h-7M6 17a2 2 0 1 0 4 0M16 17a2 2 0 1 0 4 0"/></>,
  Estadísticas:<><path d="M4 3v17h17M8 15v-4M13 15V7M18 15V4"/></>,
  Usuarios:<><path d="M16 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="10" cy="7" r="4"/><path d="M20 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75"/></>,
  Caja:<><rect x="3" y="10" width="18" height="11" rx="2"/><path d="M6 10V3h12v7M9 6h6M3 16h18M10 18.5h4"/></>,
  Proveedores:<><path d="M3 5h11v12H3V5ZM14 9h4l3 4v4h-7"/><circle cx="7" cy="18" r="2"/><circle cx="17" cy="18" r="2"/></>,
  Recepciones:<><path d="M3 5h11v12H3V5ZM14 9h4l3 4v4h-7"/><circle cx="7" cy="18" r="2"/><circle cx="17" cy="18" r="2"/></>,
  'Importar Excel':<><path d="M14 3H5v18h14V8l-5-5ZM14 3v5h5M8 15h8m-4 4v-8m-3 3 3-3 3 3"/></>,
  'Copias y ajustes':<><path d="M12 3 4 6v6c0 5 8 9 8 9s8-4 8-9V6l-8-3Z"/><path d="m8 12 3 3 5-6"/></>,
 };
 return <svg className="nav-icon" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{icons[page]}</svg>;
}
function Field({label,children,hint}:{label:string;children:React.ReactNode;hint?:string}){return <label className="field"><span>{label}</span>{children}{hint&&<small>{hint}</small>}</label>}
function Empty({children}:{children:React.ReactNode}){return <div className="empty"><span><Paw/></span><p>{children}</p></div>}
function Table({headers,rows}:{headers:string[];rows:React.ReactNode[][]}){return rows.length?<div className="table-wrap"><table className="data-table"><thead><tr>{headers.map(h=><th key={h} className={/^(Precio|Venta|Efectivo|Especial|Coste|Total|Importe|Ventas netas|Ganancia neta|Cantidad|Existencias|Mínimo|Vendido|Ya devuelto|Devolver ahora|Vendidas|Devueltas vigentes)$/.test(h)?'cell-number':undefined}>{h}</th>)}</tr></thead><tbody>{rows.map((r,i)=><tr key={i}>{r.map((c,j)=><td key={j} className={/^(Precio|Venta|Efectivo|Especial|Coste|Total|Importe|Ventas netas|Ganancia neta|Cantidad|Existencias|Mínimo|Vendido|Ya devuelto|Devolver ahora|Vendidas|Devueltas vigentes)$/.test(headers[j])?'cell-number':undefined}>{c}</td>)}</tr>)}</tbody></table></div>:<Empty>Aún no hay registros para mostrar.</Empty>}
type DeliveryLine = {id:string;description:string;code:string;unit:string;price:number;quantity:number;total:number};
type DeliveryRow = {id:string;customer_name:string;customer_surname:string;customer_address:string;customer_phone:string;delivery_date:string;delivery_slot:string;payment_method:string;delivery_status:string;payment_status:string;total:number;created_at:string;created_by:string;delivered_at?:string|null;delivered_by?:string|null;cancelled_at?:string|null;cancelled_by?:string|null;cancel_reason?:string|null;lines:DeliveryLine[]};
type DeliveryList = {deliveries:DeliveryRow[];total:number;page:number;page_size:number};
type DeliveryDone = {id:string;delivery_status:string;delivered_at:string;delivered_by_user_id:string};
type DeliveryPayment = {delivery_id:string;payment_status:string;total:number;sale_id:string};
type DeliveryCancel = {id:string;delivery_status:string;cancelled_at:string;cancelled_by_user_id:string;cancel_reason:string};
function DeliveriesPage({currency,onCancelled}:{currency:string;onCancelled:()=>Promise<boolean>}){
 const [deliveryStatus,setDeliveryStatus]=useState(''),[paymentStatus,setPaymentStatus]=useState('');
 const [fromDate,setFromDate]=useState(''),[toDate,setToDate]=useState(''),[page,setPage]=useState(0);
 const [result,setResult]=useState<DeliveryList|null>(null),[selectedId,setSelectedId]=useState<string|null>(null);
 const [loading,setLoading]=useState(true),[error,setError]=useState(''),[retry,setRetry]=useState(0);
 const [actionBusy,setActionBusy]=useState(false),[actionMessage,setActionMessage]=useState<{text:string;error:boolean}|null>(null);
 const [cancelId,setCancelId]=useState<string|null>(null),[cancelReason,setCancelReason]=useState(''),[cancelError,setCancelError]=useState('');
 const actionGate=useRef(false),actionKeys=useRef(new Map<string,string>()),preserveOnRefresh=useRef(false);
 const invalidRange=!!(fromDate&&toDate&&fromDate>toDate);
 useEffect(()=>{
  if(invalidRange){setLoading(false);setResult(null);return;}
  let active=true;
  const preserve=preserveOnRefresh.current;preserveOnRefresh.current=false;
  if(!preserve){setLoading(true);setResult(null);}
  setError('');
  const payload:Row={page,page_size:20};
  if(deliveryStatus)payload.delivery_status=deliveryStatus;
  if(paymentStatus)payload.payment_status=paymentStatus;
  if(fromDate)payload.from_date=fromDate;
  if(toDate)payload.to_date=toDate;
  void invoke<DeliveryList>('action',{kind:'delivery_list',payload}).then(data=>{
   if(!active)return;
   if(!Array.isArray(data.deliveries)||!Number.isInteger(data.total))throw new Error('Respuesta de envíos inválida');
   setResult(data);
  }).catch(cause=>{if(active)setError(String(cause));}).finally(()=>{if(active)setLoading(false);});
  return()=>{active=false;};
 },[deliveryStatus,paymentStatus,fromDate,toDate,page,retry,invalidRange]);
 const money=(amount:number)=>`${exact(amount)}${currency?' '+currency:''}`;
 const selected=result?.deliveries.find(delivery=>delivery.id===selectedId)||null;
 const closeCancel=()=>{setCancelId(null);setCancelReason('');setCancelError('');};
 const changeFilter=(setter:(value:string)=>void)=>(event:React.ChangeEvent<HTMLInputElement|HTMLSelectElement>)=>{setter(event.target.value);setPage(0);setSelectedId(null);closeCancel();};
 const markDone=async(deliveryId:string)=>{
  if(actionGate.current)return;
  actionGate.current=true;setActionBusy(true);setActionMessage(null);
  try{
   const approved=await confirm('Se marcará este envío como realizado. El cobro seguirá en su estado actual. ¿Confirmar?',{title:'Marcar envío realizado',kind:'warning'});
   if(!approved)return;
   const actionId=`done:${deliveryId}`;
   let key=actionKeys.current.get(actionId);
   if(!key){key=crypto.randomUUID();actionKeys.current.set(actionId,key);}
   const done=await invoke<DeliveryDone>('action',{kind:'delivery_mark_done',payload:{delivery_id:deliveryId,request_key:key}});
   if(done.id!==deliveryId||done.delivery_status!=='entregado')throw new Error('Respuesta de entrega inválida');
   actionKeys.current.delete(actionId);
   setResult(current=>current&&({...current,deliveries:current.deliveries.map(delivery=>delivery.id===deliveryId?{...delivery,delivery_status:'entregado',delivered_at:done.delivered_at}:delivery)}));
   setActionMessage({text:'Envío marcado como realizado. El estado de cobro no cambió.',error:false});
   preserveOnRefresh.current=true;
   setRetry(value=>value+1);
  }catch(cause){setActionMessage({text:`No se pudo marcar el envío como realizado: ${String(cause)}`,error:true});}
 finally{actionGate.current=false;setActionBusy(false);}
 };
 const confirmPayment=async(delivery:DeliveryRow)=>{
  if(actionGate.current)return;
  actionGate.current=true;setActionBusy(true);setActionMessage(null);
  try{
   const approved=await confirm(`Se registrará el cobro de ${money(delivery.total)} por ${businessLabel(delivery.payment_method)}. Debe haber una caja abierta. ¿Confirmar?`,{title:'Confirmar cobro del envío',kind:'warning'});
   if(!approved)return;
   const actionId=`payment:${delivery.id}`;
   let key=actionKeys.current.get(actionId);
   if(!key){key=crypto.randomUUID();actionKeys.current.set(actionId,key);}
   const paid=await invoke<DeliveryPayment>('action',{kind:'delivery_confirm_payment',payload:{delivery_id:delivery.id,request_key:key}});
   if(paid.delivery_id!==delivery.id||paid.payment_status!=='cobrado'||paid.total!==delivery.total||!paid.sale_id)throw new Error('Respuesta de cobro inválida');
   actionKeys.current.delete(actionId);
   setResult(current=>current&&({...current,deliveries:current.deliveries.map(row=>row.id===delivery.id?{...row,payment_status:'cobrado'}:row)}));
   setActionMessage({text:'Cobro confirmado.',error:false});
   preserveOnRefresh.current=true;
   setRetry(value=>value+1);
  }catch(cause){setActionMessage({text:`No se pudo confirmar el cobro: ${String(cause)}`,error:true});}
  finally{actionGate.current=false;setActionBusy(false);}
 };
 const cancelDelivery=async(deliveryId:string)=>{
  if(actionGate.current)return;
  const reason=cancelReason.trim();
  if(!reason){setCancelError('Indica el motivo de la cancelación.');return;}
  actionGate.current=true;setActionBusy(true);setCancelError('');setActionMessage(null);
  try{
   const approved=await confirm(`Se cancelará el envío y se repondrán sus existencias. Motivo: ${reason}. ¿Confirmar?`,{title:'Cancelar envío',kind:'warning'});
   if(!approved)return;
   const actionId=`cancel:${deliveryId}`;
   let key=actionKeys.current.get(actionId);
   if(!key){key=crypto.randomUUID();actionKeys.current.set(actionId,key);}
   const cancelled=await invoke<DeliveryCancel>('action',{kind:'delivery_cancel',payload:{delivery_id:deliveryId,request_key:key,reason}});
   if(cancelled.id!==deliveryId||cancelled.delivery_status!=='cancelado'||!cancelled.cancelled_at||!cancelled.cancelled_by_user_id||!cancelled.cancel_reason)throw new Error('Respuesta de cancelación inválida');
   actionKeys.current.delete(actionId);
   setResult(current=>current&&({...current,deliveries:current.deliveries.map(row=>row.id===deliveryId?{...row,delivery_status:'cancelado',cancelled_at:cancelled.cancelled_at,cancel_reason:cancelled.cancel_reason}:row)}));
   closeCancel();
   setActionMessage({text:'Envío cancelado. Las existencias se repusieron.',error:false});
   preserveOnRefresh.current=true;
   setRetry(value=>value+1);
   try{await onCancelled();}
   catch(cause){setActionMessage({text:`Envío cancelado, pero no se pudieron actualizar las existencias en pantalla: ${String(cause)}`,error:true});}
  }catch(cause){setActionMessage({text:`No se pudo cancelar el envío: ${String(cause)}`,error:true});}
  finally{actionGate.current=false;setActionBusy(false);}
 };
 return <section className="panel deliveries-page"><div className="panel-title"><h2>Envíos <span className="count">{result?.total??'—'}</span></h2><span className="muted">Consulta de entregas y cobros</span></div>
  <div className="history-filters delivery-filters">
   <Field label="Estado de entrega"><select value={deliveryStatus} onChange={changeFilter(setDeliveryStatus)}><option value="">Todos</option><option value="pendiente">Pendiente</option><option value="entregado">Entregado</option><option value="cancelado">Cancelado</option></select></Field>
   <Field label="Estado de cobro"><select value={paymentStatus} onChange={changeFilter(setPaymentStatus)}><option value="">Todos</option><option value="pendiente">Pendiente</option><option value="cobrado">Cobrado</option></select></Field>
   <Field label="Entrega desde"><input type="date" value={fromDate} max={toDate||undefined} onChange={changeFilter(setFromDate)}/></Field>
   <Field label="Entrega hasta"><input type="date" value={toDate} min={fromDate||undefined} onChange={changeFilter(setToDate)}/></Field>
   <button type="button" className="secondary" onClick={()=>{setDeliveryStatus('');setPaymentStatus('');setFromDate('');setToDate('');setPage(0);setSelectedId(null);closeCancel();}}>Quitar filtros</button>
  </div>
  {actionMessage&&<div className={'notice '+(actionMessage.error?'error':'success')} role={actionMessage.error?'alert':'status'}>{actionMessage.text}</div>}
  {invalidRange?<div className="notice error" role="alert">La fecha inicial no puede ser posterior a la fecha final.</div>:error?<div className="notice error" role="alert">No se pudieron cargar los envíos: {error} <button type="button" onClick={()=>setRetry(value=>value+1)}>Reintentar</button></div>:loading?<div className="empty" role="status"><p>Cargando envíos…</p></div>:result?.deliveries.length?<>
   <Table headers={['Fecha de entrega','Cliente','Total','Estado de entrega','Cobro','']} rows={result.deliveries.map(delivery=>[<>{delivery.delivery_date}<small className="block muted">{delivery.delivery_slot}</small></>,`${delivery.customer_name} ${delivery.customer_surname}`,money(delivery.total),businessLabel(delivery.delivery_status),businessLabel(delivery.payment_status),<button type="button" className="link" aria-label={`Ver envío de ${delivery.customer_name} ${delivery.customer_surname}`} onClick={()=>{setSelectedId(delivery.id);closeCancel();setActionMessage(null);}}>Ver detalle</button>])}/>
   <div className="history-pagination"><span>Página {result.page+1} de {Math.ceil(result.total/result.page_size)} · {result.total} envíos</span><button type="button" className="secondary" disabled={page===0} onClick={()=>{setPage(value=>value-1);setSelectedId(null);}}>Anterior</button><button type="button" className="secondary" disabled={(page+1)*result.page_size>=result.total} onClick={()=>{setPage(value=>value+1);setSelectedId(null);}}>Siguiente</button></div>
  </>:<Empty>No hay envíos para estos filtros.</Empty>}
  {selected&&<section className="delivery-detail" aria-label="Detalle del envío">
   <div className="panel-title"><h3>Detalle del envío</h3><button type="button" className="link" disabled={actionBusy} onClick={()=>{setSelectedId(null);closeCancel();}}>Cerrar detalle</button></div>
   <dl className="delivery-facts"><div><dt>Cliente</dt><dd>{selected.customer_name} {selected.customer_surname}</dd></div><div><dt>Teléfono</dt><dd>{selected.customer_phone}</dd></div><div><dt>Dirección de entrega</dt><dd>{selected.customer_address}</dd></div><div><dt>Fecha y franja</dt><dd>{selected.delivery_date} · {selected.delivery_slot}</dd></div><div><dt>Forma de pago</dt><dd>{businessLabel(selected.payment_method)}</dd></div><div><dt>Estado de entrega</dt><dd>{businessLabel(selected.delivery_status)}</dd></div><div><dt>Estado de cobro</dt><dd>{businessLabel(selected.payment_status)}</dd></div><div><dt>Registrado por</dt><dd>{selected.created_by}</dd></div>{selected.delivery_status==='cancelado'&&<><div><dt>Motivo de cancelación</dt><dd>{selected.cancel_reason||'No registrado'}</dd></div>{selected.cancelled_at&&<div><dt>Cancelado el</dt><dd>{date(selected.cancelled_at)}</dd></div>}{selected.cancelled_by&&<div><dt>Cancelado por</dt><dd>{selected.cancelled_by}</dd></div>}</>}</dl>
   <h4>Artículos</h4><Table headers={['Artículo','Código','Cantidad','Precio','Total']} rows={selected.lines.map(line=>[line.description,line.code,`${quantity(line.quantity)} ${line.unit}`,money(line.price),money(line.total)])}/><p className="delivery-detail-total">Total <strong>{money(selected.total)}</strong></p>
   {(selected.delivery_status==='pendiente'||(selected.delivery_status!=='cancelado'&&selected.payment_status==='pendiente'))&&<div className="delivery-detail-actions">{selected.delivery_status==='pendiente'&&<button type="button" disabled={actionBusy} onClick={()=>void markDone(selected.id)}>{actionBusy?'Procesando…':'Marcar realizado'}</button>}{selected.delivery_status!=='cancelado'&&selected.payment_status==='pendiente'&&<button type="button" disabled={actionBusy} onClick={()=>void confirmPayment(selected)}>{actionBusy?'Procesando…':'Confirmar cobro'}</button>}{selected.delivery_status==='pendiente'&&selected.payment_status==='pendiente'&&<button type="button" className="secondary delivery-cancel-trigger" disabled={actionBusy} onClick={()=>{setCancelId(selected.id);setCancelReason('');setCancelError('');setActionMessage(null);}}>Cancelar envío</button>}</div>}
   {cancelId===selected.id&&selected.delivery_status==='pendiente'&&selected.payment_status==='pendiente'&&<form className="delivery-cancel-form" aria-label="Motivo para cancelar el envío" onSubmit={event=>{event.preventDefault();void cancelDelivery(selected.id);}}><Field label="Motivo de cancelación"><textarea value={cancelReason} maxLength={2000} aria-required="true" disabled={actionBusy} onChange={event=>{setCancelReason(event.target.value);setCancelError('');}}/></Field>{cancelError&&<div className="notice error" role="alert">{cancelError}</div>}<div className="delivery-detail-actions"><button type="button" className="secondary" disabled={actionBusy} onClick={closeCancel}>Volver</button><button type="submit" disabled={actionBusy}>{actionBusy?'Procesando…':'Confirmar cancelación'}</button></div></form>}
  </section>}
 </section>;
}
function RecoverySetup({username,onConfirmed,onLogout}:{username:string;onConfirmed:()=>Promise<void>;onLogout:()=>Promise<void>}){
 const [code,setCode]=useState<string|null>(null);
 const [saved,setSaved]=useState(false);
 const [busy,setBusy]=useState(false);
 const [error,setError]=useState('');
 const enroll=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(busy)return;
  const form=event.currentTarget;
  const current_password=String(new FormData(form).get('current_password')||'');
  form.querySelectorAll<HTMLInputElement>('input[type="password"]').forEach(input=>{input.value='';});
  setBusy(true);setError('');
  try{
   const result=await invoke<{recovery_code:string}>('action',{kind:'admin_recovery_enroll',payload:{current_password}});
   if(!/^[a-f0-9]{64}$/.test(result.recovery_code))throw new Error('Respuesta de recuperación inválida');
   setCode(result.recovery_code);
  }catch{setError('No se pudo generar el código. Comprueba la contraseña actual e inténtalo de nuevo.');}
  finally{setBusy(false);}
 };
 return <div className="auth-screen"><section className="auth-card" aria-busy={busy}><div className="auth-brand"><Beagle/><span>DoggyApp</span></div><h1>Configura tu recuperación</h1><p>Hola, {username}. Guarda este código para recuperar tu acceso si olvidas la contraseña.</p>{code===null?<form onSubmit={enroll}><Field label="Contraseña actual"><input name="current_password" type="password" autoComplete="current-password" maxLength={1024} required autoFocus/></Field>{error&&<div className="notice error" role="alert">{error}</div>}<button className="full" disabled={busy}>{busy?'Generando…':'Generar código de recuperación'}</button></form>:<div className="recovery-reveal"><p>Este código se muestra una sola vez. Guárdalo en un lugar seguro antes de continuar.</p><output aria-label="Código de recuperación" className="path-box recovery-code">{code.slice(0,32)}<wbr/>{code.slice(32)}</output><label className="recovery-confirm"><input type="checkbox" checked={saved} onChange={event=>setSaved(event.target.checked)}/><span>Confirmo que guardé el código</span></label><button className="full" disabled={!saved||busy} onClick={()=>{setCode(null);setSaved(false);void onConfirmed();}}>Entrar a la tienda</button></div>}<button className="link" disabled={busy} onClick={()=>{setCode(null);setSaved(false);void onLogout();}}>Cerrar sesión</button></section></div>;
}
function RecoveryReset({onBack,onSuccess}:{onBack:()=>void;onSuccess:()=>void}){
 const [busy,setBusy]=useState(false);
 const [error,setError]=useState('');
 const submit=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(busy)return;
  const form=event.currentTarget;
  const values=new FormData(form);
  const username=String(values.get('username')||'').trim();
  const recovery_code=String(values.get('recovery_code')||'').trim();
  const new_password=String(values.get('new_password')||'');
  const confirmation=String(values.get('confirmation')||'');
  form.querySelectorAll<HTMLInputElement>('input[type="password"]').forEach(input=>{input.value='';});
  setError('');
  if(new_password!==confirmation){setError('Las contraseñas no coinciden.');return;}
  const validation=newPasswordError(new_password);
  if(validation){setError(validation);return;}
  setBusy(true);
  try{await invoke('action',{kind:'auth_recovery_reset',payload:{username,recovery_code,new_password}});onSuccess();}
  catch{setError('No se pudo recuperar la cuenta. Revisa el usuario y el código.');}
  finally{setBusy(false);}
 };
 return <div className="auth-screen"><section className="auth-card" aria-busy={busy}><div className="auth-brand"><Beagle/><span>DoggyApp</span></div><h1>Recuperar contraseña</h1><p>Introduce el código que guardaste y elige una contraseña nueva.</p><form onSubmit={submit}><Field label="Nombre de acceso"><input name="username" autoComplete="username" maxLength={64} required autoFocus/></Field><Field label="Código de recuperación"><input name="recovery_code" type="password" autoComplete="off" maxLength={64} required/></Field><Field label="Nueva contraseña"><input name="new_password" type="password" autoComplete="new-password" maxLength={1024} required/></Field><Field label="Confirmar nueva contraseña"><input name="confirmation" type="password" autoComplete="new-password" maxLength={1024} required/></Field>{error&&<div className="notice error" role="alert">{error}</div>}<button className="full" disabled={busy}>{busy?'Comprobando…':'Restablecer contraseña'}</button></form><button className="link" disabled={busy} onClick={onBack}>Volver al inicio de sesión</button></section></div>;
}
export function App(){
 const [phase,setPhase]=useState<'loading'|'bootstrap'|'login'|'recovery-setup'|'recovery-reset'|'ready'|'error'|'logout-error'>('loading');
 const [session,setSession]=useState<SessionView|null>(null);
 const [pendingAdmin,setPendingAdmin]=useState<SessionUser|null>(null);
 const [resetCompleted,setResetCompleted]=useState(false);
 const [authBusy,setAuthBusy]=useState(false);
 const [authMessage,setAuthMessage]=useState('');
 const loadSession=async()=>{
  setPhase('loading');
  setSession(null);
  setPendingAdmin(null);
  setAuthMessage('');
  try{
   const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});
   if(!status.authenticated||!status.user){setSession(null);setPhase(status.needs_bootstrap?'bootstrap':'login');return;}
   if(status.user.role==='Admin'){
    const recovery=await invoke<{configured:boolean}>('action',{kind:'admin_recovery_status',payload:{}});
    if(recovery.configured!==true){setPendingAdmin(status.user);setPhase('recovery-setup');return;}
   }
   const snapshot=await invoke<Snapshot|EmployeeSnapshot>('action',{kind:'snapshot',payload:{}});
   if((status.user.role==='Admin')!==('sales' in snapshot))throw new Error('El perfil cambió durante la carga');
   setSession({user:status.user,snapshot});
   setPhase('ready');
  }catch{
   setSession(null);
   setAuthMessage('No se pudieron cargar los datos locales. Inténtalo de nuevo.');
   setPhase('error');
  }
 };
 useEffect(()=>{if(isTauri())void loadSession();},[]);
 const submitCredentials=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(authBusy)return;
  setResetCompleted(false);
  const form=event.currentTarget;
  const values=new FormData(form);
  const username=String(values.get('username')||'').trim();
  const password=String(values.get('password')||'');
  const confirmation=String(values.get('confirmation')||'');
  if(phase==='bootstrap'&&password!==confirmation){setAuthMessage('Las contraseñas no coinciden.');return;}
  if(phase==='bootstrap'){
   const error=newPasswordError(password);
   if(error){setAuthMessage(error);return;}
  }
  form.querySelectorAll<HTMLInputElement>('input[type="password"]').forEach(input=>{input.value='';});
  setAuthBusy(true);
  setAuthMessage('');
  let created=false;
  try{
   if(phase==='bootstrap'){await invoke('action',{kind:'admin_bootstrap',payload:{username,password}});created=true;}
   await invoke('action',{kind:'auth_login',payload:{username,password}});
   await loadSession();
  }catch{
   if(created){setPhase('login');setAuthMessage('El administrador se creó, pero no se pudo abrir la sesión. Introduce las credenciales para entrar.');}
   else setAuthMessage(phase==='bootstrap'?'No se pudo crear el administrador. Revisa el nombre y usa una contraseña de al menos 8 caracteres y como máximo 1024 bytes.':'No se pudo iniciar sesión. Revisa el nombre y la contraseña.');
  }finally{setAuthBusy(false);}
 };
 const logout=async()=>{
  setSession(null);
  setPendingAdmin(null);
  setPhase('loading');
  setAuthMessage('');
  try{await invoke('action',{kind:'auth_logout',payload:{}});await loadSession();}
  catch{setAuthMessage('No se pudo cerrar la sesión. Inténtalo de nuevo.');setPhase('logout-error');}
 };
 if(!isTauri())return <div className="browser-note"><Beagle/><h1>DoggyApp</h1><p>Abre la aplicación de escritorio para trabajar con tus datos locales.</p><p>La vista del navegador no conecta con SQLite.</p><code>npm run tauri dev</code></div>;
 if(phase==='recovery-setup'&&pendingAdmin)return <RecoverySetup username={pendingAdmin.username} onConfirmed={loadSession} onLogout={logout}/>;
 if(phase==='recovery-reset')return <RecoveryReset onBack={()=>{setPhase('login');setAuthMessage('');}} onSuccess={()=>{setResetCompleted(true);setAuthMessage('');setPhase('login');}}/>;
 if(phase!=='ready'||!session)return <div className="auth-screen"><section className="auth-card" aria-busy={phase==='loading'||authBusy}><div className="auth-brand"><Beagle/><span>DoggyApp</span></div>{phase==='loading'?<><h1>Preparando tu tienda…</h1><p role="status">Comprobando tu sesión y cargando los datos locales.</p></>:phase==='error'||phase==='logout-error'?<><h1>{phase==='error'?'No se pudo abrir la tienda':'Cierre de sesión pendiente'}</h1><p role="alert">{authMessage}</p><button onClick={()=>void (phase==='error'?loadSession():logout())}>{phase==='error'?'Reintentar':'Reintentar cierre'}</button></>:<><h1>{phase==='bootstrap'?'Crea el primer administrador':'Inicia sesión'}</h1><p>{phase==='bootstrap'?'Configura el acceso principal a los datos de esta tienda.':'Introduce tus credenciales para continuar.'}</p>{phase==='login'&&resetCompleted&&<div className="notice success" role="status">Contraseña actualizada. Inicia sesión con la nueva contraseña.</div>}<form onSubmit={submitCredentials}><Field label="Nombre de acceso"><input name="username" autoComplete="username" minLength={phase==='bootstrap'?3:undefined} maxLength={64} required autoFocus/></Field><Field label="Contraseña"><input name="password" type="password" autoComplete={phase==='bootstrap'?'new-password':'current-password'} maxLength={1024} required/></Field>{phase==='bootstrap'&&<Field label="Repite la contraseña"><input name="confirmation" type="password" autoComplete="new-password" maxLength={1024} required/></Field>}{authMessage&&<div className="notice error" role="alert">{authMessage}</div>}<button className="full" type="submit" disabled={authBusy}>{authBusy?'Comprobando…':phase==='bootstrap'?'Crear administrador y entrar':'Entrar'}</button></form>{phase==='login'&&<button className="link" onClick={()=>{setAuthMessage('');setResetCompleted(false);setPhase('recovery-reset');}}>Olvidé mi contraseña</button>}</>}</section></div>;
 if(session.user.role==='Empleado')return <EmployeeWorkspace user={session.user} data={session.snapshot as EmployeeSnapshot} onLogout={logout} onSessionLost={loadSession}/>;
 return <AdminWorkspace key={session.user.id} user={session.user} initialData={session.snapshot as Snapshot} onLogout={logout} onSessionLost={loadSession}/>;
}
function EmployeeHome({data,onNavigate}:{data:EmployeeSnapshot;onNavigate:(page:'Caja'|'Ventas')=>void}){
 const activeProducts=data.products.filter(product=>product.active===1).length;
 const shift=data.active_shift;
 return <><div className="hero"><div className="hero-copy"><span className="tag">TU ESPACIO DE TRABAJO</span><h2>Todo a mano para empezar.</h2><p>Consulta tu turno y sigue con las tareas de la tienda.</p><div className="hero-actions"><button type="button" onClick={()=>onNavigate('Ventas')}>Ir a ventas</button><button type="button" className="hero-secondary" onClick={()=>onNavigate('Caja')}>Ver caja</button></div></div><div className="pet-art" aria-hidden="true"><div className="beagle-seal"><Beagle/></div></div></div><div className="stats"><article><span>Productos activos</span><strong>{activeProducts}</strong><small>Disponibles en el catálogo de la tienda</small></article><article><span>Turno de caja</span><strong>{shift?'Abierto':'Cerrado'}</strong><small>{shift?`${shiftLabel(shift.shift)} · ${shift.business_date}`:'Sin turno abierto'}</small></article></div></>;
}
function EmployeeWorkspace({user,data,onLogout,onSessionLost}:{user:SessionUser;data:EmployeeSnapshot;onLogout:()=>Promise<void>;onSessionLost:()=>Promise<void>}){
 const [page,setPage]=useState<'Inicio'|'Caja'|'Ventas'|'Envíos'|'Productos'|'Recepciones'>('Inicio');
 const [query,setQuery]=useState('');
 const [snapshot,setSnapshot]=useState<EmployeeSnapshot>(data);
 const [cashStatus,setCashStatus]=useState<CashStatus>(null);
 const [cashLoading,setCashLoading]=useState(true);
 const [cashError,setCashError]=useState(false);
 const [busy,setBusy]=useState(false);
 const [notice,setNotice]=useState<{text:string;error:boolean}|null>(null);
 const gate=useRef(false);
 const keys=useRef(new Map<string,string>());
 const refresh=async()=>{
  const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});
  if(!status.authenticated||status.user?.id!==user.id||status.user.role!=='Empleado'){await onSessionLost();return false;}
  const next=await invoke<EmployeeSnapshot>('action',{kind:'snapshot',payload:{}});
  if(!Array.isArray(next.products)||'sales' in next){await onSessionLost();return false;}
  setSnapshot(next);
  return true;
 };
 const refreshCash=async()=>{
  setCashLoading(true);setCashError(false);
  try{setCashStatus(await invoke<CashStatus>('action',{kind:'cash_status',payload:{}}));}
  catch{setCashError(true);}
  finally{setCashLoading(false);}
 };
 useEffect(()=>{const timer=setInterval(()=>{if(!gate.current)void refresh().catch(()=>void onSessionLost());},30000);return()=>clearInterval(timer);},[user.id]);
 useEffect(()=>{if(page==='Caja')void refreshCash();},[page]);
 const runEmployee=async(kind:string,payload:Row={},success='Cambios guardados',_mutation=true):Promise<any>=>{
  if(!['sale','delivery_create','return','return_undo','cash_open','cash_move','cash_close','supplier_receive'].includes(kind)||gate.current)return null;
  gate.current=true;
  setBusy(true);
  setNotice(null);
  const signature=kind+JSON.stringify(payload);
  let key=keys.current.get(signature);
  if(!key){key=crypto.randomUUID();keys.current.set(signature,key);}
  try{
   const result=await invoke('action',{kind,payload:{...payload,request_key:key}});
   if(!(await refresh()))return null;
   if(page==='Caja')await refreshCash();
   keys.current.delete(signature);
   setNotice({text:success,error:false});
   return result;
  }catch(error){
   try{const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});if(!status.authenticated||status.user?.id!==user.id||status.user.role!=='Empleado'){await onSessionLost();return null;}}catch{await onSessionLost();return null;}
   if(kind==='return_undo')try{await refresh();}catch{await onSessionLost();return null;}
   setNotice({text:String(error),error:true});
   return null;
  }finally{gate.current=false;setBusy(false);}
 };
 const money=(amount:number)=>`${exact(amount)}${snapshot.config.currency?' '+snapshot.config.currency:''}`;
 const shift=snapshot.active_shift;
 return <div className="app"><aside><div className="brand"><div className="brand-icon"><Beagle/></div><div>DoggyApp<small>EL DÍA A DÍA DE TU TIENDA</small></div></div><div className="nav-label">MI NEGOCIO</div><nav aria-label="Secciones de la tienda">{(['Inicio','Caja','Ventas','Envíos','Productos','Recepciones'] as const).map(name=><button key={name} className={page===name?'active':''} aria-current={page===name?'page':undefined} onClick={()=>{if(name==='Caja')setCashLoading(true);setPage(name);setNotice(null);}}><NavIcon page={name}/>{name}</button>)}</nav><div className="shop"><div>D</div><span>{snapshot.config.shop_name}<small>Gestión local · v0.1.1</small></span></div></aside><main><header><span>Tu tienda <b>/</b> {page}</span><div className="header-right"><span className={shift?'tag green':'tag'}>{shift?`● ${shiftLabel(shift.shift)} abierta`:'○ Sin turno abierto'}</span><span>{user.username} · Empleado</span><button className="session-logout" disabled={busy} onClick={()=>void onLogout()}>Cerrar sesión</button></div></header><div className="content"><div className="page-title"><div><h1>{page==='Inicio'?'Inicio':page==='Ventas'?'Registrar una venta':page==='Caja'?'Caja':page==='Recepciones'?'Recepciones':page==='Envíos'?'Envíos':'Productos'}</h1><p>{page==='Inicio'?'Tus tareas de hoy, en un solo lugar.':page==='Ventas'?'Prepara el pedido y confirma el cobro.':page==='Caja'?'Abre, registra movimientos y cierra el turno actual.':page==='Recepciones'?'Registra los productos recibidos de un proveedor.':page==='Envíos'?'Consulta entregas y cobros pendientes.':'Consulta el catálogo y las existencias disponibles.'}</p></div><div className="offline"><i/> Sin conexión necesaria</div></div>{notice&&<div className={'notice '+(notice.error?'error':'success')} role={notice.error?'alert':'status'}>{notice.text}<button aria-label="Cerrar aviso" onClick={()=>setNotice(null)}>×</button></div>}<fieldset className="workspace" disabled={busy} aria-busy={busy}>{page==='Inicio'?<EmployeeHome data={snapshot} onNavigate={setPage}/>:page==='Productos'?<section className="panel"><div className="panel-title"><h2>Catálogo <span className="count">{snapshot.products.length}</span></h2><input className="search" aria-label="Buscar productos" placeholder="Nombre, código o barras…" value={query} onChange={event=>setQuery(event.target.value)}/></div><Table headers={['Producto','Código / barras','Precios','Existencias']} rows={snapshot.products.filter(product=>(product.name+product.code+(product.barcode||'')).toLowerCase().includes(query.toLowerCase())).map(product=>[<><b>{product.name}</b><ProductSupplier product={product} suppliers={snapshot.suppliers}/></>,<>{product.code}<small className="block muted">{product.barcode||'Sin código de barras'}</small></>,<ProductPriceValues product={product} money={money}/>,`${quantity(product.stock)} ${product.unit}`])}/></section>:page==='Ventas'?<Sales data={snapshot} run={runEmployee} money={money} current={shift||undefined} employee/>:page==='Caja'?<EmployeeCash status={cashStatus} loading={cashLoading} error={cashError} refresh={refreshCash} run={runEmployee} money={money}/>:page==='Envíos'?<DeliveriesPage currency={snapshot.config.currency} onCancelled={refresh}/>:<EmployeeReceipts data={snapshot} run={runEmployee}/>}</fieldset><footer><span><Paw/> DoggyApp · Hecho para cuidar tu negocio</span><span>{busy?'Guardando…':'Almacenamiento local'}</span></footer></div></main></div>;
}
function EmployeeReceipts({data,run}:{data:EmployeeSnapshot;run:(kind:string,payload?:Row,success?:string)=>Promise<any>}){
 const [supplierId,setSupplierId]=useState('');
 const [reference,setReference]=useState('');
 const [productId,setProductId]=useState('');
 const [amount,setAmount]=useState('1');
 const [lines,setLines]=useState<{product_id:string;quantity:string}[]>([]);
 const [error,setError]=useState('');
 const [result,setResult]=useState<{id:string;lines:number;supplier:string}|null>(null);
 const [confirmationPending,setConfirmationPending]=useState(false);
 const confirming=useRef(false);
 const products=data.products.filter(product=>product.active===1);
 const addLine=()=>{
  const product=products.find(item=>item.id===productId);
  const parsed=fixed(amount.trim(),3);
  if(!product){setError('Selecciona un producto.');return;}
  if(parsed===null||parsed<=0n||parsed>1_000_000_000_000n||(product.unit==='unidad'&&parsed%1000n!==0n)){setError('Introduce una cantidad positiva válida para la unidad del producto.');return;}
  if(lines.some(line=>line.product_id===productId)){setError('Ese producto ya está en la recepción.');return;}
  if(lines.length>=500){setError('La recepción admite hasta 500 productos.');return;}
  setLines([...lines,{product_id:productId,quantity:amount.trim()}]);
  setProductId('');setAmount('1');setError('');setResult(null);
 };
 const submit=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(confirming.current)return;
  const supplier=data.suppliers?.find(item=>item.id===supplierId);
  if(!supplier){setError('Selecciona un proveedor.');return;}
  if(!lines.length){setError('Agrega al menos un producto.');return;}
  setError('');
  confirming.current=true;setConfirmationPending(true);
  let approved=false;
  try{
   approved=await confirm(`¿Registrar ${lines.length} producto${lines.length===1?'':'s'} recibido${lines.length===1?'':'s'} de ${supplier.name}?`,{title:'Confirmar recepción',kind:'warning'});
  }catch{setError('No se pudo confirmar la recepción. Inténtalo de nuevo.');}
  finally{confirming.current=false;setConfirmationPending(false);}
  if(!approved)return;
  const receipt=await run('supplier_receive',{supplier_id:supplierId,reference:reference.trim(),lines},'Recepción registrada. Las existencias están actualizadas.');
  if(!receipt)return;
  setResult({id:receipt.id,lines:receipt.lines,supplier:supplier.name});
  setSupplierId('');setReference('');setProductId('');setAmount('1');setLines([]);setError('');
 };
 return <section className="panel employee-receipts" aria-labelledby="employee-receipts-title">
  <h2 id="employee-receipts-title">Nueva recepción de proveedor</h2>
  <p className="muted">Selecciona el proveedor y los productos que llegaron. Las existencias se actualizarán al confirmar.</p>
  {result&&<div className="receipt-result" role="status"><b>Recepción registrada</b><span>Proveedor: {result.supplier}</span><span>Productos: {result.lines}</span><span>Referencia interna: {result.id}</span></div>}
  <form onSubmit={submit}>
   <div className="form-grid two"><Field label="Proveedor"><select value={supplierId} onChange={event=>{setSupplierId(event.target.value);setError('');setResult(null);}} required><option value="">Selecciona un proveedor</option>{data.suppliers?.map(supplier=><option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}</select></Field><Field label="Referencia del proveedor (opcional)"><input value={reference} maxLength={2000} onChange={event=>{setReference(event.target.value);setResult(null);}} placeholder="Ej. albarán o factura"/></Field></div>
   {!data.suppliers?.length&&<p className="negative">No hay proveedores disponibles. Pide a Admin que registre uno.</p>}
   {!products.length&&<p className="negative">No hay productos activos disponibles para recibir.</p>}
   <div className="receipt-add"><Field label="Producto"><select value={productId} onChange={event=>{setProductId(event.target.value);setError('');}}><option value="">Selecciona un producto</option>{products.filter(product=>!lines.some(line=>line.product_id===product.id)).map(product=><option key={product.id} value={product.id}>{product.name} · {product.code}</option>)}</select></Field><Field label="Cantidad"><input value={amount} inputMode="decimal" maxLength={24} onChange={event=>{setAmount(event.target.value);setError('');}} placeholder="Ej. 2 o 1,250"/></Field><button type="button" className="secondary" onClick={addLine}>Agregar producto</button></div>
   {lines.length>0&&<div className="receipt-lines"><h3>Productos a recibir</h3>{lines.map(line=>{const product=data.products.find(item=>item.id===line.product_id);return <div className="receipt-line" key={line.product_id}><span><b>{product?.name||line.product_id}</b><small>{line.quantity} {product?.unit||''}</small></span><button type="button" className="link" aria-label={`Quitar ${product?.name||line.product_id}`} onClick={()=>{setLines(lines.filter(item=>item!==line));setResult(null);}}>Quitar</button></div>;})}</div>}
   {error&&<p className="negative" role="alert">{error}</p>}
   <button type="submit" disabled={confirmationPending}>{confirmationPending?'Confirmando…':'Confirmar recepción'}</button>
  </form>
 </section>;
}
function EmployeeCash({status,loading,error,refresh,run,money}:{status:CashStatus;loading:boolean;error:boolean;refresh:()=>Promise<void>;run:(kind:string,payload?:Row,success?:string)=>Promise<any>;money:(amount:number)=>string}){
 if(loading)return <section className="panel" role="status">Cargando caja…</section>;
 if(error)return <section className="panel"><p role="alert">No se pudo consultar la caja abierta.</p><button type="button" onClick={()=>void refresh()}>Reintentar</button></section>;
 return <>
  <div className="stats"><article><span>Turno activo</span><strong>{status?shiftLabel(status.shift):'Sin turno'}</strong><small>{status?status.business_date:'Prepara un nuevo turno'}</small></article><article><span>Fondo inicial</span><strong>{status?money(status.opening):'—'}</strong></article><article><span>Efectivo esperado</span><strong>{status?money(status.expected):'—'}</strong><small>Fondo inicial + entradas − salidas</small></article></div>
  <CashControls current={status} run={run}/>
 </>;
}
function CashControls({current,run}:{current?:{business_date:string;shift:string;expected?:number|null;live_expected?:number}|null;run:(kind:string,payload?:Row,success?:string)=>Promise<any>}){
 return <div className="columns cash-controls">
  <section className="panel"><h2>{current?`Cerrar turno ${shiftLabel(current.shift).toLowerCase()}`:'Abrir un turno'}</h2><form key={current?`${current.business_date}-${current.shift}`:'closed'} onSubmit={async event=>{const form=event.currentTarget;const values=formData(event);const payload=current?{...values,business_date:current.business_date,shift:current.shift}:values;if(!current||await confirm(`¿Cerrar el turno ${shiftLabel(current.shift).toLowerCase()} con el efectivo contado? El cierre se conservará en el historial.`,{title:'Cerrar caja',kind:'warning'})){if(await run(current?'cash_close':'cash_open',payload,current?'Turno cerrado':'Turno abierto'))form.reset();}}}>{!current&&<div className="form-grid two"><Field label="Fecha comercial"><input name="business_date" type="date" required defaultValue={businessDate()}/></Field><Field label="Turno"><select name="shift" defaultValue="manana"><option value="manana">Mañana</option><option value="tarde">Tarde</option></select></Field></div>}<Field label={current?'Efectivo contado':'Fondo inicial'} hint="Importe con dos decimales, separado por coma"><input name="amount" required defaultValue="0,00"/></Field><button>{current?'Confirmar cierre':'Abrir caja'}</button></form></section>
  <section className="panel"><h2>Entrada o salida de efectivo · {current?shiftLabel(current.shift).toLowerCase():'turno actual'}</h2><form key={current?`${current.business_date}-${current.shift}-${current.live_expected??current.expected??''}`:'closed'} onSubmit={async event=>{const form=event.currentTarget;const values=formData(event);if(await run('cash_move',values,'Movimiento de efectivo registrado'))form.reset();}}><div className="form-grid two"><Field label="Tipo"><select name="kind"><option value="entrada">Entrada</option><option value="salida">Salida</option></select></Field><Field label="Importe"><input name="amount" required placeholder="0,00"/></Field></div><Field label="Motivo"><input name="reason" required placeholder="Ej. Pago de transporte"/></Field><button disabled={!current}>Registrar efectivo</button></form></section>
 </div>;
}
function AdminWorkspace({user,initialData,onLogout,onSessionLost}:{user:SessionUser;initialData:Snapshot;onLogout:()=>Promise<void>;onSessionLost:()=>Promise<void>}){
 const [page,setPage]=useState('Inicio'),[data,setData]=useState<Snapshot>(initialData),[busy,setBusy]=useState(false),[notice,setNotice]=useState<{text:string;error:boolean}|null>(null);
 const [statistics,setStatistics]=useState<Statistics|null>(null),[statisticsLoading,setStatisticsLoading]=useState(false),[statisticsError,setStatisticsError]=useState<string|null>(null);
 const [statisticsPrintTarget,setStatisticsPrintTarget]=useState<'period'|'product'>('period');
 const gate=useRef(false),exporting=useRef(false),keys=useRef(new Map<string,string>());
 const refresh=async():Promise<boolean>=>{const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});if(!status.authenticated||status.user?.id!==user.id||status.user.role!=='Admin'){await onSessionLost();return false;}const snapshot=await invoke<Snapshot|EmployeeSnapshot>('action',{kind:'snapshot',payload:{}});if(!('sales' in snapshot)){await onSessionLost();return false;}setData(snapshot);return true;};
 const refreshStatistics=async()=>{setStatisticsLoading(true);setStatisticsError(null);try{setStatistics(await invoke<Statistics>('action',{kind:'statistics',payload:{}}));}catch(e){try{const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});if(!status.authenticated||status.user?.id!==user.id||status.user.role!=='Admin'){await onSessionLost();return;}}catch{await onSessionLost();return;}setStatisticsError(String(e));}finally{setStatisticsLoading(false);}};
 useEffect(()=>{const timer=setInterval(()=>{if(!gate.current)refresh().catch(()=>void onSessionLost());},30000);return()=>clearInterval(timer);},[]);
 useEffect(()=>{if(page==='Estadísticas')void refreshStatistics();},[page]);
 async function run(kind:string,payload:Row={},success='Cambios guardados',mutation=true):Promise<any>{if(gate.current)return null;gate.current=true;setBusy(true);setNotice(null);const signature=kind+JSON.stringify(payload);let key=keys.current.get(signature);if(!key){key=crypto.randomUUID();keys.current.set(signature,key);}
 try{const result=await invoke<any>('action',{kind,payload:{...payload,request_key:key}});if(mutation&&!(await refresh()))return null;keys.current.delete(signature);if(success)setNotice({text:success,error:false});return result;}catch(e){try{const status=await invoke<AuthStatus>('action',{kind:'auth_status',payload:{}});if(!status.authenticated||status.user?.id!==user.id||status.user.role!=='Admin'){await onSessionLost();return null;}}catch{await onSessionLost();return null;}if(kind==='return_undo')try{await refresh();}catch{await onSessionLost();return null;}setNotice({text:String(e),error:true});return null;}finally{gate.current=false;setBusy(false);}}
 async function exportCsv(kind:'catalogo'|'inventario'){
  if(gate.current||exporting.current)return;
  exporting.current=true;
  setBusy(true);
  setNotice(null);
  try{
   const path=await save({title:kind==='catalogo'?'Exportar catálogo CSV':'Exportar inventario CSV',defaultPath:kind==='catalogo'?'catalogo.csv':'inventario.csv',filters:[{name:'Archivo CSV',extensions:['csv']}]});
   if(path===null){setNotice({text:'Exportación cancelada. No se creó ningún archivo.',error:false});return;}
   await run('csv_export_save',{kind,path},'CSV guardado en el destino elegido.',false);
  }catch(error){setNotice({text:`No se pudo exportar el CSV: ${String(error)}`,error:true});}
  finally{exporting.current=false;setBusy(false);}
 }
 const money=(n:number)=>`${exact(n)}${data?.config.currency?' '+data.config.currency:''}`;
 const current=data.cash_sessions.find(s=>!s.closed_at);
 const cashTotal=current?current.live_expected:0;
 const last=data.last_backup?JSON.parse(data.last_backup):null;
 return <div className="app"><aside><div className="brand"><div className="brand-icon"><Beagle/></div><div>DoggyApp<small>EL DÍA A DÍA DE TU TIENDA</small></div></div><div className="nav-label">MI NEGOCIO</div><nav aria-label="Secciones de la tienda">{pages.map(p=><button className={page===p?'active':''} aria-current={page===p?'page':undefined} key={p} onClick={()=>{setPage(p);setNotice(null);}}><NavIcon page={p}/>{p}{p==='Ventas'&&<small>+</small>}</button>)}</nav><div className="shop"><div>D</div><span>{data.config.shop_name}<small>Gestión local · v0.1.1</small></span></div></aside>
 <main><header><span>Tu tienda <b>/</b> {page}</span><div className="header-right"><span className={current?'tag green':'tag'}>{current?`● ${shiftLabel(current.shift)} abierta`:'○ Caja cerrada'}</span><span>{user.username} · Admin</span><button className="session-logout" disabled={busy} onClick={()=>void onLogout()}>Cerrar sesión</button><span>{new Date().toLocaleDateString('es-ES',{day:'numeric',month:'long'})}</span></div></header><div className="content"><div className="page-title"><div><h1>{page==='Inicio'?'Todo listo para un buen día.':page==='Estadísticas'?'Estadísticas de venta':page}</h1><p>{({Inicio:'Tu negocio de un vistazo. Cada producto, cada venta, en su lugar.',Productos:'Tu catálogo, con precios y códigos siempre a mano.',Inventario:'Registra lo que entra y conoce lo que queda.',Ventas:'Vende con tranquilidad. El stock se actualiza al confirmar.',Envíos:'Consulta entregas y cobros pendientes.',Estadísticas:'Consulta ventas netas y ganancias por periodo y turno.',Caja:'Controla el efectivo desde la apertura hasta el cierre.',Proveedores:'Las personas que ayudan a mantener tu tienda en marcha.','Importar Excel':'Trae tu catálogo paso a paso, revisando antes de guardar.','Usuarios':'Consulta las cuentas y su estado de acceso.','Copias y ajustes':'Cuida tus datos y prepárate para cambiar de equipo.'} as Row)[page]}</p></div><div className="actions page-actions">{(page==='Productos'||page==='Inventario')&&<button type="button" className="secondary" disabled={busy} onClick={()=>void exportCsv(page==='Productos'?'catalogo':'inventario')}>Exportar CSV</button>}<div className="offline"><i/> Sin conexión necesaria</div></div></div>
 {notice&&<div className={'notice '+(notice.error?'error':'success')} role={notice.error?'alert':'status'}>{notice.text}<button aria-label="Cerrar aviso" onClick={()=>setNotice(null)}>×</button></div>}
 {data.backup_error&&<div className="notice error">No se pudo completar la copia: {data.backup_error}<button onClick={()=>setPage('Copias y ajustes')}>Revisar</button></div>}
 {!data.config.currency&&<div className="notice warn">Selecciona la moneda de tu tienda antes de registrar ventas.<button onClick={()=>setPage('Copias y ajustes')}>Configurar</button></div>}
 <fieldset className="workspace" disabled={busy} aria-busy={busy}>
 {page==='Inicio'&&<><div className="hero"><div className="hero-copy"><span className="tag">HECHO PARA TU PETSHOP</span><h2>Más tiempo para ellos.<br/>Tu tienda, en orden.</h2><p>Productos, ventas y existencias,<br/>juntos en un solo lugar.</p><div className="hero-actions"><button onClick={()=>setPage('Ventas')}>＋ Nueva venta</button><button className="hero-secondary" onClick={()=>setPage('Productos')}>Ver catálogo →</button></div></div><div className="pet-art" aria-hidden="true"><div className="beagle-seal"><Beagle/></div></div></div>
 <div className="stats"><article><span>Productos en catálogo</span><strong>{data.products.length}</strong><small>Listos para tu tienda</small></article><article><span>Ventas registradas</span><strong>{data.sales.length}{data.sales.length===200?'+':''}</strong><small>Últimas operaciones</small></article><article><span>Efectivo en caja</span><strong>{money(cashTotal)}</strong><small>{current?'Turno actual':'Abre una caja para empezar'}</small></article><article><span>Productos sin stock</span><strong>{data.products.filter(p=>p.stock===0).length}</strong><small>Una oportunidad para reponer</small></article></div>
 <div className="columns"><section className="panel"><div className="panel-title"><h2>Últimas ventas</h2><button className="link" onClick={()=>setPage('Ventas')}>Ver todas →</button></div><Table headers={['Fecha','Pago','Total']} rows={data.sales.slice(0,5).map(s=>[date(s.created_at),businessLabel(s.payment),<b>{money(s.total)}</b>])}/></section><section className="panel"><h2>Un negocio bien cuidado</h2><div className="checklist"><div><span>01</span><p><b>Completa tu catálogo</b><small>Crea productos o importa un archivo Excel.</small></p></div><div><span>02</span><p><b>Registra tus existencias</b><small>Cada movimiento conserva su historia.</small></p></div><div><span>03</span><p><b>Guarda una copia</b><small>{last?'Última: '+new Date(last.time*1000).toLocaleString('es-ES'):'Todavía no hay una copia completada.'}</small></p></div></div><button className="secondary full" onClick={()=>setPage('Copias y ajustes')}>Revisar mis copias →</button></section></div></>}
 {page==='Productos'&&<><CatalogPrintView products={data.products} shopName={data.config.shop_name} currency={data.config.currency}/><Products data={data} run={run} money={money}/></>}
 {page==='Inventario'&&<><InventoryPrintView products={data.products} shopName={data.config.shop_name}/><LowStockList products={data.products}/><Inventory data={data} run={run}/></>}
 {page==='Ventas'&&<><SalesPrintView shopName={data.config.shop_name} currency={data.config.currency}/><Sales data={data} run={run} money={money} current={current}/></>}{page==='Envíos'&&<DeliveriesPage currency={data.config.currency} onCancelled={refresh}/>}
 {page==='Estadísticas'&&<><StatisticsView data={statistics} loading={statisticsLoading} error={statisticsError} currency={data.config.currency} shopName={data.config.shop_name} refresh={refreshStatistics} printSelected={statisticsPrintTarget==='period'} onPrintSelect={()=>setStatisticsPrintTarget('period')}/><ProductStatisticsView shopName={data.config.shop_name} printSelected={statisticsPrintTarget==='product'} onPrintSelect={()=>setStatisticsPrintTarget('product')}/></>}
 {page==='Usuarios'&&<UsersPage onSessionLost={onSessionLost}/>}
 {page==='Caja'&&<Cash data={data} run={run} money={money} current={current} total={cashTotal}/>}
 {page==='Proveedores'&&<Suppliers data={data} run={run}/>}
 {page==='Importar Excel'&&<Importer data={data} run={run} money={money}/>}
 {page==='Copias y ajustes'&&<Settings data={data} run={run} refresh={refresh} last={last}/>}
 </fieldset><footer><span><Paw/> DoggyApp · Hecho para cuidar tu negocio</span><span>{busy?'Guardando…':'Almacenamiento local'}</span></footer></div></main></div>;
}
export function CatalogPrintView({products,shopName,currency}:{products:Row[];shopName:string;currency:string}){
 const [query,setQuery]=useState(''),[category,setCategory]=useState('');
 const [generatedAt,setGeneratedAt]=useState(()=>new Date());
 const [printError,setPrintError]=useState(''),[printing,setPrinting]=useState(false);
 const activeProducts=products.filter(product=>product.active===1);
 const categories=[...new Set(activeProducts.map(product=>String(product.category||'')).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'es'));
 const search=query.trim().toLocaleLowerCase('es');
 const filtered=activeProducts.filter(product=>(!category||product.category===category)&&(!search||[product.name,product.code,product.barcode,product.category].some(value=>String(value||'').toLocaleLowerCase('es').includes(search))));
 const money=(cents:number)=>`${exact(cents)}${currency?' '+currency:''}`;
 const print=async()=>{setPrintError('');setPrinting(true);flushSync(()=>setGeneratedAt(new Date()));try{await invoke('print_report');}catch(error){setPrintError(`No se pudo abrir la impresión: ${String(error)}`);}finally{setPrinting(false);}};
 return <section className="panel print-proof catalog-print" aria-label="Catálogo imprimible">
  <div className="print-controls"><div className="print-heading"><div><h2>Imprimir catálogo activo</h2><p>El PDF incluye los productos activos que coinciden con estos filtros.</p></div><span className="print-count">{filtered.length} producto{filtered.length===1?'':'s'}</span></div><div className="print-filter-controls"><Field label="Buscar en catálogo imprimible"><input type="search" value={query} onChange={event=>setQuery(event.target.value)} placeholder="Nombre, código, barras o categoría"/></Field><Field label="Categoría del catálogo imprimible"><select value={category} onChange={event=>setCategory(event.target.value)}><option value="">Todas las categorías</option>{categories.map(value=><option key={value} value={value}>{value}</option>)}</select></Field><button type="button" disabled={printing} onClick={()=>void print()}>{printing?'Abriendo impresión…':'Imprimir / Guardar como PDF'}</button></div>{printError&&<p role="alert" className="notice error">{printError}</p>}</div>
  <article className="print-report catalog-print-report" aria-label="Reporte de catálogo activo">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Catálogo de productos activos</h2><p>Generado: <time dateTime={generatedAt.toISOString()}>{generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p><b>Filtros:</b> Estado: activos · Búsqueda: {query.trim()||'Sin búsqueda'} · Categoría: {category||'Todas'}</p><p><b>{filtered.length}</b> producto{filtered.length===1?'':'s'}</p></div>
   {filtered.length===0?<p>No hay productos activos que coincidan con los filtros.</p>:<table className="catalog-print-table"><colgroup><col className="catalog-name"/><col className="catalog-code"/><col className="catalog-barcode"/><col className="catalog-category"/><col className="catalog-prices"/></colgroup><thead><tr><th scope="col">Nombre</th><th scope="col">Código</th><th scope="col">Barras</th><th scope="col">Categoría</th><th scope="col">Precios</th></tr></thead><tbody>{filtered.map(product=><tr key={product.id}><td>{product.name}</td><td>{product.code}</td><td>{product.barcode||'—'}</td><td>{product.category||'—'}</td><td className="catalog-price-values"><span>Venta: {money(product.price)}</span><span>Efectivo: {money(product.cash_price??product.price)}</span><span>Especial: {product.special_price==null?'—':money(product.special_price)}</span></td></tr>)}</tbody></table>}
  </article>
 </section>;
}
export function InventoryPrintView({products,shopName}:{products:Row[];shopName:string}){
 const [generatedAt,setGeneratedAt]=useState(()=>new Date());
 const [printError,setPrintError]=useState(''),[printing,setPrinting]=useState(false);
 const [reportKind,setReportKind]=useState<'stock'|'movements'>('stock');
 const [fromDate,setFromDate]=useState(''),[toDate,setToDate]=useState('');
 const [history,setHistory]=useState<StockHistoryReport|null>(null);
 const print=async()=>{
  setPrintError('');setPrinting(true);
  try{
   if(reportKind==='movements'){
    if(!fromDate||!toDate||fromDate>toDate)throw new Error('Selecciona un rango de fechas válido.');
    setHistory(null);
    const result=await invoke<StockHistoryReport>('action',{kind:'stock_history_report',payload:{from_date:fromDate,to_date:toDate}});
    if(result.from_date!==fromDate||result.to_date!==toDate||!Array.isArray(result.movements)||result.movements.length!==result.total)throw new Error('El reporte de movimientos está incompleto.');
    flushSync(()=>{setHistory(result);setGeneratedAt(new Date());});
   }else flushSync(()=>setGeneratedAt(new Date()));
   try{await invoke('print_report');}catch(error){setPrintError(`No se pudo abrir la impresión: ${String(error)}`);}
  }catch(error){setPrintError(`No se pudo preparar el reporte: ${String(error)}`);}
  finally{setPrinting(false);}
 };
 return <section className="panel print-proof inventory-print" aria-label="Existencias imprimibles">
  <div className="print-controls"><div className="print-heading"><div><h2>Imprimir inventario</h2><p>Consulta las existencias actuales o todos los movimientos de un rango.</p></div><span className="print-count">{reportKind==='stock'?`${products.length} productos`:history?`${history.total} movimientos`:'Máximo 2.000 movimientos'}</span></div><div className="print-filter-controls"><Field label="Reporte"><select value={reportKind} disabled={printing} onChange={event=>{setReportKind(event.target.value as 'stock'|'movements');setHistory(null);setPrintError('');}}><option value="stock">Existencias actuales</option><option value="movements">Movimientos por fechas</option></select></Field>{reportKind==='movements'&&<><Field label="Desde"><input type="date" value={fromDate} disabled={printing} max={toDate||undefined} onChange={event=>{setFromDate(event.target.value);setHistory(null);}}/></Field><Field label="Hasta"><input type="date" value={toDate} disabled={printing} min={fromDate||undefined} onChange={event=>{setToDate(event.target.value);setHistory(null);}}/></Field></>}<button type="button" disabled={printing||(reportKind==='movements'&&(!fromDate||!toDate||fromDate>toDate))} onClick={()=>void print()}>{printing?'Abriendo impresión…':'Imprimir / Guardar como PDF'}</button></div>{printError&&<p role="alert" className="notice error">{printError}</p>}</div>
  {reportKind==='stock'?<article className="print-report inventory-print-report" aria-label="Reporte de existencias actuales">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Existencias actuales</h2><p>Generado: <time dateTime={generatedAt.toISOString()}>{generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p>Productos activos e inactivos · Cantidades del estado consultado</p><p><b>{products.length}</b> producto{products.length===1?'':'s'}</p></div>
   {products.length===0?<p>No hay productos registrados.</p>:<table className="catalog-print-table inventory-print-table"><colgroup><col className="inventory-name"/><col className="inventory-code"/><col className="inventory-quantity"/><col className="inventory-unit"/></colgroup><thead><tr><th scope="col">Producto</th><th scope="col">Código</th><th scope="col">Cantidad</th><th scope="col">Unidad</th></tr></thead><tbody>{products.map(product=><tr key={product.id}><td>{product.name}</td><td>{product.code}</td><td className="inventory-quantity-value">{quantity(product.stock)}</td><td>{product.unit}</td></tr>)}</tbody></table>}
  </article>:history&&<article className="print-report inventory-print-report" aria-label="Reporte de movimientos de inventario">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Movimientos de inventario</h2><p>Generado: <time dateTime={generatedAt.toISOString()}>{generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p>Desde {history.from_date} hasta {history.to_date}, inclusive · Fecha de registro UTC</p><p><b>{history.total}</b> movimiento{history.total===1?'':'s'}</p></div>
   {history.total===0?<p>No hay movimientos en este rango.</p>:<table className="catalog-print-table stock-history-print-table"><colgroup><col className="history-date"/><col className="history-product"/><col className="history-kind"/><col className="history-quantity"/><col className="history-reason"/></colgroup><thead><tr><th>Fecha UTC</th><th>Producto</th><th>Tipo</th><th>Cantidad</th><th>Motivo</th></tr></thead><tbody>{history.movements.map(m=><tr key={m.id}><td>{m.created_at}</td><td>{m.name}<small className="block">{m.code}</small></td><td>{businessLabel(m.kind)}</td><td>{m.quantity>0?'+':''}{quantity(m.quantity)} {m.unit}</td><td>{m.reason}</td></tr>)}</tbody></table>}
  </article>}
 </section>;
}
export function SalesPrintView({shopName,currency}:{shopName:string;currency:string}){
 const [fromDate,setFromDate]=useState(''),[toDate,setToDate]=useState('');
 const [report,setReport]=useState<SalesPrintReport|null>(null);
 const [generatedAt,setGeneratedAt]=useState(()=>new Date());
 const [printError,setPrintError]=useState(''),[printing,setPrinting]=useState(false);
 const print=async()=>{
  setPrintError('');setPrinting(true);setReport(null);
  try{
   if(!fromDate||!toDate||fromDate>toDate)throw new Error('Selecciona un rango de fechas válido.');
   const result=await invoke<SalesPrintReport>('action',{kind:'sales_print_report',payload:{from_date:fromDate,to_date:toDate}});
   if(result.from_date!==fromDate||result.to_date!==toDate||
      !Array.isArray(result.sales)||result.sales.length!==result.total||
      !Array.isArray(result.sale_lines)||result.sale_lines.length!==result.total_lines||
      !Array.isArray(result.returns)||result.returns.length!==result.total_returns||
      !Array.isArray(result.return_lines)||result.return_lines.length!==result.total_return_lines)
    throw new Error('El reporte de ventas está incompleto.');
   flushSync(()=>{setReport(result);setGeneratedAt(new Date());});
   try{await invoke('print_report');}catch(error){setPrintError(`No se pudo abrir la impresión: ${String(error)}`);}
  }catch(error){setPrintError(`No se pudo preparar el reporte: ${String(error)}`);}
  finally{setPrinting(false);}
 };
 const linesBySale=new Map<string,Row[]>();
 const returnsBySale=new Map<string,Row[]>();
 for(const line of report?.sale_lines||[]){if(!linesBySale.has(line.sale_id))linesBySale.set(line.sale_id,[]);linesBySale.get(line.sale_id)!.push(line);}
 for(const item of report?.returns||[]){if(!returnsBySale.has(item.sale_id))returnsBySale.set(item.sale_id,[]);returnsBySale.get(item.sale_id)!.push(item);}
 const returnStatus=(saleId:string)=>{
  const lines=linesBySale.get(saleId)||[];
  const returned=lines.reduce((sum,line)=>sum+line.returned,0);
  if(returned>0)return lines.every(line=>line.returned===line.quantity)?'Devuelta / anulada':'Devolución parcial';
  return (returnsBySale.get(saleId)||[]).some(item=>item.status==='reversed')?'Devolución revertida':'Sin devolución';
 };
 return <section className="panel print-proof sales-print" aria-label="Ventas imprimibles">
  <div className="print-controls"><div className="print-heading"><div><h2>Imprimir ventas por fechas</h2><p>Registro interno de todas las ventas del rango consultado.</p></div><span className="print-count">{report?`${report.total} venta${report.total===1?'':'s'} incluidas`:'Máximo 2.000 ventas'}</span></div><div className="print-filter-controls"><Field label="Desde"><input type="date" value={fromDate} disabled={printing} max={toDate||undefined} onChange={event=>{setFromDate(event.target.value);setReport(null);setPrintError('');}}/></Field><Field label="Hasta"><input type="date" value={toDate} disabled={printing} min={fromDate||undefined} onChange={event=>{setToDate(event.target.value);setReport(null);setPrintError('');}}/></Field><button type="button" disabled={printing||!fromDate||!toDate||fromDate>toDate} onClick={()=>void print()}>{printing?'Abriendo impresión…':'Imprimir / Guardar como PDF'}</button></div>{printError&&<p role="alert" className="notice error">{printError}</p>}</div>
  {report&&<article className="print-report sales-print-report" aria-label="Reporte de ventas por fechas">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Ventas · registro interno</h2><p>Generado: <time dateTime={generatedAt.toISOString()}>{generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p>Desde {report.from_date} hasta {report.to_date}, inclusive · Fecha de registro UTC</p><p><b>{report.total}</b> venta{report.total===1?'':'s'} incluidas</p></div>
   {report.total===0?<p>No hay ventas en este rango.</p>:<table className="catalog-print-table sales-print-table"><colgroup><col className="sales-date"/><col className="sales-reference"/><col className="sales-payment"/><col className="sales-total"/><col className="sales-return"/></colgroup><thead><tr><th scope="col">Fecha UTC</th><th scope="col">Referencia interna</th><th scope="col">Pago</th><th scope="col">Total</th><th scope="col">Estado de devolución</th></tr></thead><tbody>{report.sales.map(sale=><tr key={sale.id}><td>{sale.created_at}</td><td>{sale.id}</td><td>{businessLabel(sale.payment)}</td><td className="sales-total-value">{exact(sale.total)}{currency?' '+currency:''}</td><td>{returnStatus(sale.id)}</td></tr>)}</tbody></table>}
  </article>}
 </section>;
}
type Account={id:string;username:string;role:'Admin'|'Empleado';active:boolean;deleted_at?:string|null};
function UsersPage({onSessionLost}:{onSessionLost:()=>Promise<void>}){
 const [users,setUsers]=useState<Account[]|null>(null),[error,setError]=useState(false),[attempt,setAttempt]=useState(0);
 const [creating,setCreating]=useState(false),[createError,setCreateError]=useState(''),[createSuccess,setCreateSuccess]=useState('');
 const [actionMessage,setActionMessage]=useState<{text:string;error:boolean}|null>(null);
 const passwordInput=useRef<HTMLInputElement>(null);
 useEffect(()=>{
  let active=true;
  setUsers(null);setError(false);
  invoke<{users:Account[]}>('action',{kind:'user_list',payload:{}})
   .then(result=>{if(active)setUsers(result.users);})
   .catch(()=>{if(active)setError(true);});
  return()=>{active=false;};
 },[attempt]);
 const createEmployee=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(creating)return;
  const values=new FormData(event.currentTarget);
  const username=String(values.get('username')||'').trim();
  const password=String(values.get('password')||'');
  const passwordError=newPasswordError(password);
  if(passwordError){setCreateError(passwordError);setCreateSuccess('');if(passwordInput.current)passwordInput.current.value='';return;}
  setCreating(true);setCreateError('');setCreateSuccess('');
  try{
   await invoke('action',{kind:'user_create_employee',payload:{username,password}});
   setCreateSuccess(`La cuenta de ${username} se creó correctamente.`);
   setAttempt(value=>value+1);
  }catch(error){
   setCreateError(employeeCreationError(error));
  }finally{
   if(passwordInput.current)passwordInput.current.value='';
   setCreating(false);
  }
 };
 return <section className="panel" aria-labelledby="users-title">
  <div className="panel-title"><h2 id="users-title">Usuarios {users&&<span className="count">{users.length}</span>}</h2></div>
  <section className="user-create" aria-labelledby="create-employee-title">
   <h3 id="create-employee-title">Crear cuenta de Empleado</h3>
   <form onSubmit={createEmployee}>
    <div className="form-grid two">
     <Field label="Nombre de acceso"><input name="username" autoComplete="off" minLength={3} maxLength={64} pattern="[A-Za-z0-9._-]+" title="Usa entre 3 y 64 letras, números, puntos, guiones o guiones bajos" required/></Field>
     <Field label="Contraseña"><input ref={passwordInput} name="password" type="password" autoComplete="new-password" maxLength={1024} required/></Field>
    </div>
    {createError&&<div className="notice error" role="alert">{createError}</div>}
    {createSuccess&&<div className="notice success" role="status">{createSuccess}</div>}
    <button type="submit" disabled={creating}>{creating?'Creando cuenta…':'Crear empleado'}</button>
   </form>
  </section>
  {actionMessage&&<div className={'notice '+(actionMessage.error?'error':'success')} role={actionMessage.error?'alert':'status'}>{actionMessage.text}</div>}
  <section className="user-list" aria-label="Cuentas existentes">
   {error?<div className="notice error" role="alert">No se pudo cargar la lista de usuarios. Inténtalo de nuevo.<button type="button" onClick={()=>setAttempt(value=>value+1)}>Reintentar</button></div>:users===null?<p role="status">Cargando usuarios…</p>:users.length===0?<Empty>Aún no hay cuentas de usuario.</Empty>:<Table headers={['Nombre','Rol','Estado','Acciones']} rows={users.map(user=>[<b key={user.id}>{user.username}</b>,user.role,<span key={`${user.id}-state`} className={`tag ${user.active&&!user.deleted_at?'green':''}`}>{user.deleted_at?'Eliminado':user.active?'Activo':'Inactivo'}</span>,user.role==='Empleado'&&!user.deleted_at?<EmployeeActions key={`${user.id}-actions`} user={user} onRefresh={()=>setAttempt(value=>value+1)} onMessage={setActionMessage}/>:<span key={`${user.id}-no-actions`}>—</span>])}/>}
  </section>
  <AdminPasswordForm onSessionLost={onSessionLost}/>
 </section>;
}
function AdminPasswordForm({onSessionLost}:{onSessionLost:()=>Promise<void>}){
 const [changing,setChanging]=useState(false),[message,setMessage]=useState('');
 const changePassword=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(changing)return;
  const form=event.currentTarget;
  const values=new FormData(form);
  const currentPassword=String(values.get('current_password')||'');
  const newPassword=String(values.get('new_password')||'');
  const confirmation=String(values.get('confirmation')||'');
  form.reset();
  setMessage('');
  if(newPassword!==confirmation){setMessage('Las contraseñas nuevas no coinciden.');return;}
  const passwordError=newPasswordError(newPassword);
  if(passwordError){setMessage(passwordError);return;}
  setChanging(true);
  try{
   await invoke('action',{kind:'admin_change_own_password',payload:{current_password:currentPassword,new_password:newPassword}});
   await onSessionLost();
  }catch{
   setMessage('No se pudo cambiar la contraseña. Comprueba la contraseña actual e inténtalo de nuevo.');
  }finally{setChanging(false);}
 };
 return <section className="user-create" aria-labelledby="admin-password-title">
  <h3 id="admin-password-title">Mi cuenta · Cambiar contraseña</h3>
  <p>Al cambiarla, tendrás que iniciar sesión con la nueva contraseña.</p>
  <form onSubmit={changePassword} aria-busy={changing}>
   <Field label="Contraseña actual"><input name="current_password" type="password" autoComplete="current-password" maxLength={1024} required/></Field>
   <div className="form-grid two">
    <Field label="Nueva contraseña"><input name="new_password" type="password" autoComplete="new-password" maxLength={1024} required/></Field>
    <Field label="Confirmar nueva contraseña"><input name="confirmation" type="password" autoComplete="new-password" maxLength={1024} required/></Field>
   </div>
   {message&&<div className="notice error" role="alert">{message}</div>}
   <button type="submit" disabled={changing}>{changing?'Cambiando contraseña…':'Cambiar mi contraseña'}</button>
  </form>
 </section>;
}
function EmployeeActions({user,onRefresh,onMessage}:{user:Account;onRefresh:()=>void;onMessage:(message:{text:string;error:boolean}|null)=>void}){
 const [showPassword,setShowPassword]=useState(false),[busy,setBusy]=useState(false);
 const passwordInput=useRef<HTMLInputElement>(null);
 const deactivate=async()=>{
  let approved=false;
  try{approved=await confirm(`¿Desactivar la cuenta de ${user.username}? No podrá volver a iniciar sesión hasta que se reactive.`,{title:'Desactivar empleado',kind:'warning'});}
  catch{onMessage({text:'No se pudo confirmar la desactivación. Inténtalo de nuevo.',error:true});return;}
  if(!approved)return;
  setBusy(true);onMessage(null);
  try{
   await invoke('action',{kind:'user_deactivate_employee',payload:{user_id:user.id}});
   onMessage({text:`La cuenta de ${user.username} se desactivó.`,error:false});
   onRefresh();
  }catch{
   onMessage({text:'No se pudo desactivar la cuenta. Actualiza la lista e inténtalo de nuevo.',error:true});
  }finally{setBusy(false);}
 };
 const reactivate=async()=>{
  if(busy)return;
  setBusy(true);onMessage(null);
  try{
   await invoke('action',{kind:'user_reactivate_employee',payload:{user_id:user.id}});
   onMessage({text:`La cuenta de ${user.username} se reactivó.`,error:false});
   onRefresh();
  }catch{
   onMessage({text:'No se pudo reactivar la cuenta. Actualiza la lista e inténtalo de nuevo.',error:true});
  }finally{setBusy(false);}
 };
 const remove=async()=>{
  if(busy)return;
  let approved=false;
  try{approved=await confirm(`¿Eliminar la cuenta de ${user.username}? Esta acción es irreversible: no podrá volver a iniciar sesión ni reactivarse. Su nombre y sus operaciones históricas se conservarán.`,{title:'Eliminar empleado',kind:'warning'});}
  catch{onMessage({text:'No se pudo confirmar la eliminación. Inténtalo de nuevo.',error:true});return;}
  if(!approved)return;
  setBusy(true);onMessage(null);
  try{
   await invoke('action',{kind:'user_delete_employee',payload:{user_id:user.id}});
   onMessage({text:`La cuenta de ${user.username} se eliminó.`,error:false});
   onRefresh();
  }catch{
   onMessage({text:'No se pudo eliminar la cuenta. Actualiza la lista e inténtalo de nuevo.',error:true});
  }finally{setBusy(false);}
 };
 const setPassword=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(busy)return;
  const password=String(new FormData(event.currentTarget).get('password')||'');
  const passwordError=newPasswordError(password);
  if(passwordError){onMessage({text:passwordError,error:true});if(passwordInput.current)passwordInput.current.value='';return;}
  setBusy(true);onMessage(null);
  try{
   await invoke('action',{kind:'user_set_employee_password',payload:{user_id:user.id,password}});
   onMessage({text:`La contraseña de ${user.username} se actualizó.`,error:false});
   onRefresh();
  }catch(error){
   onMessage({text:employeePasswordError(error),error:true});
  }finally{
   if(passwordInput.current)passwordInput.current.value='';
   setBusy(false);
  }
 };
 return <div className="actions user-row-actions">
  {user.active?<><button type="button" className="secondary" disabled={busy} onClick={()=>{setShowPassword(value=>!value);onMessage(null);}}>{showPassword?'Ocultar':'Cambiar contraseña'}</button>
  <button type="button" className="secondary" disabled={busy} onClick={()=>void deactivate()}>{busy?'Procesando…':`Desactivar ${user.username}`}</button></>:<button type="button" className="secondary" disabled={busy} onClick={()=>void reactivate()}>{busy?'Procesando…':`Reactivar ${user.username}`}</button>}
  <button type="button" className="secondary" disabled={busy} onClick={()=>void remove()}>{busy?'Procesando…':`Eliminar ${user.username}`}</button>
  {user.active&&showPassword&&<form className="user-password-form" onSubmit={setPassword}>
   <label className="field">Contraseña nueva<input ref={passwordInput} name="password" type="password" autoComplete="new-password" maxLength={1024} required/></label>
   <button type="submit" disabled={busy}>{busy?'Guardando…':'Guardar contraseña'}</button>
   <button type="button" className="secondary" disabled={busy} onClick={()=>{if(passwordInput.current)passwordInput.current.value='';setShowPassword(false);}}>Cancelar</button>
  </form>}
 </div>;
}
function employeeCreationError(error:unknown){
 const message=String(error).toLowerCase();
 if(message.includes('unique constraint')||message.includes('users.username'))return 'Ese nombre de acceso ya está en uso. Elige otro.';
 if(message.includes('contraseña debe tener'))return 'La contraseña debe tener al menos 8 caracteres y como máximo 1024 bytes.';
 if(message.includes('nombre de acceso debe tener'))return 'El nombre debe tener entre 3 y 64 caracteres y usar solo letras, números, punto, guion o guion bajo.';
 return 'No se pudo crear la cuenta. Comprueba los datos e inténtalo de nuevo.';
}
function employeePasswordError(error:unknown){
 const message=String(error).toLowerCase();
 if(message.includes('contraseña debe tener'))return 'La contraseña debe tener al menos 8 caracteres y como máximo 1024 bytes.';
 if(message.includes('no existe un empleado activo'))return 'La cuenta ya no está activa. Actualiza la lista e inténtalo de nuevo.';
 return 'No se pudo cambiar la contraseña. Comprueba los datos e inténtalo de nuevo.';
}
type Props={data:Snapshot;run:(kind:string,payload?:Row,success?:string,mutation?:boolean)=>Promise<any>;money?:(n:number)=>string};
const formData=(e:React.FormEvent<HTMLFormElement>)=>{e.preventDefault();return Object.fromEntries(new FormData(e.currentTarget)) as Record<string,string>;};
const statisticsViews=[['daily','Diaria por turno'],['weekly','Semanal'],['monthly','Mensual'],['semesters','Semestral'],['yearly','Anual']] as const;
function periodDate(value:string){return new Date(`${value}T12:00:00`).toLocaleDateString('es-ES',{day:'2-digit',month:'2-digit',year:'numeric'});}
const statisticsPeriodLabel=(row:StatisticsPeriod,view:keyof Statistics)=>view==='daily'?periodDate(row.start):`${periodDate(row.start)} – ${periodDate(row.end_exclusive)} · fin excluido`;
const statisticsShiftLabel=(shift?:string|null)=>shift==='manana'?'Mañana':shift==='tarde'?'Tarde':'Turno sin identificar';
function StatisticsProfit({row,currency}:{row:StatisticsPeriod;currency:string}){return row.net_profit_cents===null?<span className="negative">Desconocida<small className="block">{row.unknown_cost_lines} línea(s) sin coste histórico</small></span>:<b>{exactMoney(row.net_profit_cents,currency)}</b>;}
export function StatisticsView({data,loading,error,currency,shopName,refresh,printSelected,onPrintSelect}:{data:Statistics|null;loading:boolean;error:string|null;currency:string;shopName:string;refresh:()=>Promise<void>;printSelected:boolean;onPrintSelect:()=>void}){
 const [view,setView]=useState<keyof Statistics>('daily');
 const [fromDate,setFromDate]=useState(''),[toDate,setToDate]=useState('');
 const [generatedAt,setGeneratedAt]=useState(()=>new Date());
 const [printing,setPrinting]=useState(false),[printError,setPrintError]=useState('');
 const rows=(data?.[view]||[]).filter(row=>(!fromDate||row.start>=fromDate)&&(!toDate||row.start<=toDate));
 const viewLabel=statisticsViews.find(([key])=>key===view)![1];
 const datesLabel=`Desde ${fromDate||'sin límite'} hasta ${toDate||'sin límite'} · inicio del periodo, inclusive`;
 const print=async()=>{
  if(!data||loading||error||fromDate&&toDate&&fromDate>toDate)return;
  setPrinting(true);setPrintError('');
  flushSync(()=>{onPrintSelect();setGeneratedAt(new Date());});
  try{await invoke('print_report');}catch(cause){setPrintError(`No se pudo abrir la impresión: ${String(cause)}`);}finally{setPrinting(false);}
 };
 return <section className={`panel print-proof statistics-print${printSelected?' print-selected':''}`} aria-label="Estadísticas imprimibles">
  <div className="print-controls">
   <div className="panel-title"><div><h2>Ventas netas y ganancias</h2><small className="muted">Ventas menos devoluciones · ganancias según costes históricos registrados</small></div><button type="button" className="secondary" disabled={loading||printing} onClick={()=>void refresh()}>{loading?'Actualizando…':'Actualizar'}</button></div>
   <div className="statistics-tabs" role="tablist" aria-label="Periodo de estadísticas">{statisticsViews.map(([key,label])=><button type="button" role="tab" aria-selected={view===key} className={view===key?'selected':''} disabled={printing} key={key} onClick={()=>setView(key)}>{label}</button>)}</div>
   <div className="print-filter-controls"><Field label="Desde (inicio del periodo)"><input type="date" value={fromDate} max={toDate||undefined} disabled={printing} onChange={event=>setFromDate(event.target.value)}/></Field><Field label="Hasta (inicio del periodo)"><input type="date" value={toDate} min={fromDate||undefined} disabled={printing} onChange={event=>setToDate(event.target.value)}/></Field><button type="button" disabled={printing||loading||!!error||!data||!!fromDate&&!!toDate&&fromDate>toDate} onClick={()=>void print()}>{printing?'Abriendo impresión…':'Imprimir / Guardar como PDF'}</button></div>
   <p className="muted">{datesLabel}</p>
   {error&&<div className="notice error" role="alert">No se pudieron cargar las estadísticas: {error}<button type="button" onClick={()=>void refresh()}>Reintentar</button></div>}
   {printError&&<p role="alert" className="notice error">{printError}</p>}
   {loading&&!data?<div className="empty"><p>Cargando estadísticas…</p></div>:data&&!loading&&!error?rows.length?<Table headers={[view==='daily'?'Fecha':'Periodo',...(view==='daily'?['Turno']:[]),'Ventas netas','Ganancia neta']} rows={rows.map(row=>[statisticsPeriodLabel(row,view),...(view==='daily'?[statisticsShiftLabel(row.shift)]:[]),<b>{exactMoney(row.net_sales_cents,currency)}</b>,<StatisticsProfit row={row} currency={currency}/>])}/>:<Empty>No hay ventas ni devoluciones para este periodo.</Empty>:null}
  </div>
  {data&&!loading&&!error&&<article className="print-report statistics-print-report" aria-label="Reporte de estadísticas por periodo">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Estadísticas de venta · {viewLabel}</h2><p>Generado: <time dateTime={generatedAt.toISOString()}>{generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p>{datesLabel}</p><p><b>{rows.length}</b> periodo{rows.length===1?'':'s'} incluido{rows.length===1?'':'s'}</p></div>
   {rows.length===0?<p>No hay ventas ni devoluciones para este periodo.</p>:<table className="catalog-print-table statistics-print-table"><thead><tr><th>{view==='daily'?'Fecha':'Periodo'}</th>{view==='daily'&&<th>Turno</th>}<th>Ventas netas</th><th>Ganancia neta</th></tr></thead><tbody>{rows.map((row,index)=><tr key={`${row.start}-${row.shift||''}-${index}`}><td>{statisticsPeriodLabel(row,view)}</td>{view==='daily'&&<td>{statisticsShiftLabel(row.shift)}</td>}<td>{exactMoney(row.net_sales_cents,currency)}</td><td><StatisticsProfit row={row} currency={currency}/></td></tr>)}</tbody></table>}
  </article>}
 </section>;
}
export function ProductStatisticsView({shopName='',printSelected=true,onPrintSelect=()=>{}}:{shopName?:string;printSelected?:boolean;onPrintSelect?:()=>void}={}){
 const today=businessDate();
 const [fromDate,setFromDate]=useState(today),[toDate,setToDate]=useState(today);
 const [view,setView]=useState<'sold'|'without_sales'>('sold');
 const [report,setReport]=useState<ProductStatistics|null>(null),[loading,setLoading]=useState(false),[error,setError]=useState('');
 const [printed,setPrinted]=useState<{report:ProductStatistics;view:'sold'|'without_sales';generatedAt:Date}|null>(null);
 const [printing,setPrinting]=useState(false),[printError,setPrintError]=useState('');
 const [retry,setRetry]=useState(0);
 useEffect(()=>{
  if(!fromDate||!toDate||fromDate>toDate){setReport(null);setError('Selecciona un rango válido: la fecha inicial debe ser anterior o igual a la final.');setLoading(false);return;}
  let current=true;
  setLoading(true);setError('');setReport(null);
  void invoke<ProductStatistics>('action',{kind:'product_statistics',payload:{from_date:fromDate,to_date:toDate}})
   .then(result=>{if(current)setReport(result);})
   .catch(err=>{if(current)setError(String(err));})
   .finally(()=>{if(current)setLoading(false);});
  return()=>{current=false;};
 },[fromDate,toDate,retry]);
 const rows=report?.[view]||[];
 const printable=!!report&&!loading&&!error&&report.from_date===fromDate&&report.to_date===toDate;
 const print=async()=>{
  if(!report||!printable)return;
  setPrinting(true);setPrintError('');
  flushSync(()=>{onPrintSelect();setPrinted({report,view,generatedAt:new Date()});});
  try{await invoke('print_report');}catch(cause){setPrintError(`No se pudo abrir la impresión: ${String(cause)}`);}finally{setPrinting(false);}
 };
 const printedRows=printed?.report[printed.view]||[];
 const printedView=printed?.view==='sold'?'Más vendidos':'Activos sin ventas en el periodo';
 return <section className={`panel product-statistics print-proof product-statistics-print${printSelected?' print-selected':''}`} aria-labelledby="product-statistics-title">
  <div className="print-controls">
  <div className="panel-title"><div><h2 id="product-statistics-title">Productos por periodo</h2><p>Ventas por fecha comercial; devoluciones vigentes por fecha de registro. Las cifras se muestran por separado.</p></div></div>
  <div className="form-grid two"><Field label="Desde"><input type="date" value={fromDate} disabled={printing} onChange={e=>{setFromDate(e.target.value);setPrinted(null);}}/></Field><Field label="Hasta"><input type="date" value={toDate} disabled={printing} onChange={e=>{setToDate(e.target.value);setPrinted(null);}}/></Field></div>
  <p className="muted">Rango inclusivo: {fromDate||'—'} a {toDate||'—'}.</p>
  <div className="statistics-tabs" role="tablist" aria-label="Vista de productos"><button type="button" role="tab" aria-selected={view==='sold'} className={view==='sold'?'selected':''} disabled={printing} onClick={()=>{setView('sold');setPrinted(null);}}>Más vendidos</button><button type="button" role="tab" aria-selected={view==='without_sales'} className={view==='without_sales'?'selected':''} disabled={printing} onClick={()=>{setView('without_sales');setPrinted(null);}}>Activos sin ventas en el periodo</button></div>
  {loading&&<p role="status">Cargando productos…</p>}
  {error&&<div className="notice error" role="alert">No se pudo consultar el periodo: {error}<button type="button" onClick={()=>setRetry(n=>n+1)}>Reintentar</button></div>}
  {report&&!loading&&!error&&(rows.length?<Table headers={['Producto','Código','Vendidas','Devueltas vigentes']} rows={rows.map(row=>[<b>{row.name}{!row.active&&<small className="block muted">Inactivo</small>}</b>,row.code,`${reportQuantity(row.sold_quantity)} ${row.unit}`,`${reportQuantity(row.returned_quantity)} ${row.unit}`])}/>:<p className="muted">{view==='sold'?'No hay productos vendidos en este periodo.':'No hay productos activos sin ventas en este periodo.'}</p>)}
  <div className="print-filter-controls"><button type="button" disabled={!printable||printing} onClick={()=>void print()}>{printing?'Abriendo impresión…':'Imprimir / Guardar como PDF'}</button></div>
  {printError&&<p role="alert" className="notice error">{printError}</p>}
  </div>
  {printed&&<article className="print-report product-statistics-print-report" aria-label="Reporte de productos por periodo">
   <div className="print-report-heading"><p className="print-shop">{shopName}</p><h2>Productos por periodo · {printedView}</h2><p>Generado: <time dateTime={printed.generatedAt.toISOString()}>{printed.generatedAt.toLocaleString('es-ES',{dateStyle:'long',timeStyle:'short'})}</time></p></div>
   <div className="catalog-print-summary"><p>Desde {printed.report.from_date} hasta {printed.report.to_date}, inclusive · Ventas por fecha comercial; devoluciones por fecha de registro</p><p><b>{printedRows.length}</b> producto{printedRows.length===1?'':'s'}</p></div>
   {printedRows.length===0?<p>{printed.view==='sold'?'No hay productos vendidos en este periodo.':'No hay productos activos sin ventas en este periodo.'}</p>:<table className="catalog-print-table product-statistics-print-table"><thead><tr><th>Producto</th><th>Código</th><th>Vendidas</th><th>Devueltas vigentes</th></tr></thead><tbody>{printedRows.map(row=><tr key={row.product_id}><td>{row.name}{!row.active&&<small className="block">Inactivo</small>}</td><td>{row.code}</td><td>{reportQuantity(row.sold_quantity)} {row.unit}</td><td>{reportQuantity(row.returned_quantity)} {row.unit}</td></tr>)}</tbody></table>}
  </article>}
 </section>;
}
function LowStockList({products}:{products:Row[]}){
 const lowStock=products.filter(product=>product.active===1&&product.stock_minimum!=null&&product.stock<=product.stock_minimum);
 return <section className="panel low-stock-panel" aria-labelledby="low-stock-title">
  <div className="panel-title"><div><h2 id="low-stock-title">Productos por reponer <span className="count">{lowStock.length}</span></h2><p>Productos activos con existencias iguales o inferiores a su mínimo.</p></div><span className="tag amber">STOCK BAJO</span></div>
  {lowStock.length?<Table headers={['Producto','Existencias','Mínimo']} rows={lowStock.map(product=>[<b>{product.name}</b>,`${quantity(product.stock)} ${product.unit}`,`${quantity(product.stock_minimum)} ${product.unit}`])}/>:<p className="muted">No hay productos activos en su mínimo configurado.</p>}
 </section>;
}

function ProductPercentageAdjustment({productId,run,onApplied}:{productId:string;run:Props['run'];onApplied:()=>void}){
 const [field,setField]=useState('price'),[direction,setDirection]=useState<'increase'|'decrease'>('increase'),[percentage,setPercentage]=useState('');
 const [preview,setPreview]=useState<PercentagePreview|null>(null),[loading,setLoading]=useState(false),[error,setError]=useState('');
 const version=useRef(0),applying=useRef(false);
 useEffect(()=>()=>{version.current++;},[]);
 const invalidate=()=>{version.current++;setPreview(null);setLoading(false);setError('');};
 const requestPreview=async()=>{
  const current=++version.current;
  setPreview(null);setError('');setLoading(true);
  try{
   const result=await invoke<PercentagePreview>('action',{kind:'product_percentage_preview',payload:{product_id:productId,field,direction,percentage}});
   if(version.current===current)setPreview(result);
  }catch(cause){if(version.current===current)setError(String(cause));}
  finally{if(version.current===current)setLoading(false);}
 };
 const apply=async()=>{
  if(!preview||applying.current)return;
  const shown=preview,current=version.current;
  applying.current=true;
  try{
   if(!await confirm(`¿Aplicar el ajuste a este importe? Actual: ${exact(shown.original_cents)} ${shown.currency}. Propuesto: ${exact(shown.new_cents)} ${shown.currency}.`,{title:'Confirmar ajuste porcentual',kind:'warning'}))return;
   if(version.current!==current)return;
   const result=await run('product_percentage_confirm',{product_id:shown.product_id,field:shown.field,direction:shown.direction,percentage:shown.percentage,original_cents:shown.original_cents,currency:shown.currency},'Importe actualizado.');
   invalidate();
   if(result)onApplied();
  }catch(cause){setError(String(cause));}
  finally{applying.current=false;}
 };
 return <section className="price-adjust" aria-label="Ajuste porcentual de un importe">
  <div className="price-adjust-heading"><h3>Ajustar un importe por porcentaje</h3><p>Elige un campo y revisa el resultado antes de aplicarlo.</p></div>
  <div className="price-adjust-fields">
   <Field label="Importe a ajustar"><select value={field} onChange={event=>{invalidate();setField(event.target.value);}}><option value="price">Precio de venta</option><option value="cost">Coste</option><option value="cash_price">Precio en efectivo</option><option value="special_price">Precio especial</option></select></Field>
   <Field label="Tipo de ajuste"><select value={direction} onChange={event=>{invalidate();setDirection(event.target.value as 'increase'|'decrease');}}><option value="increase">Subida</option><option value="decrease">Bajada</option></select></Field>
   <Field label="Porcentaje" hint="Positivo; coma y hasta seis decimales"><input inputMode="decimal" value={percentage} onChange={event=>{invalidate();setPercentage(event.target.value);}} placeholder="Ej. 10,5"/></Field>
  </div>
  <div className="price-adjust-actions"><button type="button" className="secondary" disabled={loading||!percentage.trim()} onClick={()=>void requestPreview()}>{loading?'Calculando…':'Ver vista previa'}</button>{preview&&<button type="button" className="link" onClick={invalidate}>Cancelar vista previa</button>}</div>
  {error&&<p role="alert" className="negative">{error}</p>}
  {preview&&<div className="price-adjust-preview" role="status"><div className="price-adjust-value"><span>Importe actual:</span><strong>{exact(preview.original_cents)} {preview.currency}</strong></div><span className="price-adjust-arrow" aria-hidden="true">→</span><div className="price-adjust-value"><span>Importe propuesto:</span><strong>{exact(preview.new_cents)} {preview.currency}</strong></div><button type="button" onClick={()=>void apply()}>Aplicar ajuste</button></div>}
 </section>;
}

function BatchPercentageAdjustment({products,suppliers,run}:{products:Row[];suppliers:Row[];run:Props['run']}){
 const [query,setQuery]=useState(''),[category,setCategory]=useState(''),[supplierId,setSupplierId]=useState(''),[selectedIds,setSelectedIds]=useState<string[]>([]);
 const [field,setField]=useState<'cost'|'price'|'cash_price'>('price'),[direction,setDirection]=useState<'increase'|'decrease'>('increase'),[percentage,setPercentage]=useState('');
 const [preview,setPreview]=useState<BatchPercentagePreview|null>(null),[loading,setLoading]=useState(false),[error,setError]=useState('');
 const version=useRef(0),applying=useRef(false);
 useEffect(()=>()=>{version.current++;},[]);
 const invalidate=()=>{version.current++;setPreview(null);setError('');setLoading(false);};
 const selection=products.filter(product=>selectedIds.includes(product.id));
 const missingCash=field==='cash_price'&&selection.some(product=>product.cash_price==null);
 const search=query.trim().toLocaleLowerCase('es');
 const categories=[...new Set(products.map(product=>String(product.category||'')).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'es'));
 const visible=products.filter(product=>(!search||[product.name,product.code,product.barcode].some(value=>String(value||'').toLocaleLowerCase('es').includes(search)))&&(!category||product.category===category)&&(!supplierId||(supplierId==='__none__'?!product.supplier_id:product.supplier_id===supplierId)));
 const visibleUnselected=visible.filter(product=>!selectedIds.includes(product.id));
 const visibleSelected=visible.filter(product=>selectedIds.includes(product.id));
 const fieldLabel=field==='cost'?'coste':field==='cash_price'?'precio en efectivo':'precio de venta';
 const actionLabel=direction==='decrease'?'bajar':'subir',nounLabel=direction==='decrease'?'bajada':'subida';
 const toggle=(id:string)=>{if(!selectedIds.includes(id)&&selectedIds.length>=1000)return;invalidate();setSelectedIds(previous=>previous.includes(id)?previous.filter(value=>value!==id):[...previous,id]);};
 const selectVisible=()=>{if(!visibleUnselected.length||selectedIds.length+visibleUnselected.length>1000)return;invalidate();setSelectedIds(previous=>[...previous,...visibleUnselected.map(product=>product.id)]);};
 const clearVisible=()=>{if(!visibleSelected.length)return;invalidate();const ids=new Set(visibleSelected.map(product=>product.id));setSelectedIds(previous=>previous.filter(id=>!ids.has(id)));};
 const requestPreview=async()=>{
  const current=++version.current;
  setPreview(null);setError('');setLoading(true);
  try{
   const result=await invoke<BatchPercentagePreview>('action',{kind:'product_percentage_batch_preview',payload:{product_ids:selectedIds,field,direction,percentage}});
   if(version.current===current)setPreview(result);
  }catch(cause){if(version.current===current)setError(String(cause));}
  finally{if(version.current===current)setLoading(false);}
 };
 const apply=async()=>{
  if(!preview||applying.current)return;
  const shown=preview,current=version.current;
  applying.current=true;
  try{
   const shownAction=shown.direction==='decrease'?'Bajar':'Subir',shownNoun=shown.direction==='decrease'?'bajada':'subida';
   const proposed=shown.items.slice(0,5).map(item=>`${item.name}: ${exact(item.original_cents)} → ${exact(item.new_cents)} ${shown.currency}`).join('\n');
   const remaining=shown.items.length>5?`\nY ${shown.items.length-5} producto${shown.items.length-5===1?'':'s'} más; revisa sus importes en la vista previa.`:'';
   if(!await confirm(`¿${shownAction} ${shown.percentage}% el ${fieldLabel} de ${shown.items.length} producto${shown.items.length===1?'':'s'}?\nImportes actuales → propuestos:\n${proposed}${remaining}`,{title:`Confirmar ${shownNoun} de importes`,kind:'warning'}))return;
   if(version.current!==current)return;
   const result=await run('product_percentage_batch_confirm',{product_ids:shown.items.map(item=>item.product_id),field:shown.field,direction:shown.direction,percentage:shown.percentage,currency:shown.currency,items:shown.items.map(item=>({product_id:item.product_id,original_cents:item.original_cents}))},'Importes actualizados.');
   invalidate();
   if(result)setSelectedIds([]);
  }catch(cause){setError(String(cause));}
  finally{applying.current=false;}
 };
 return <section className="panel bulk-price-adjust" aria-label={`${direction==='decrease'?'Bajada':'Subida'} porcentual de varios productos`}>
  <div className="panel-title"><div><h2>Modificar importe de productos</h2><p>Busca y marca productos. El porcentaje se aplicará a un solo tipo de importe.</p></div><span className="count">{selectedIds.length} seleccionados</span></div>
  <div className="bulk-price-filters">
   <Field label={`Buscar productos para la ${nounLabel}`}><input type="search" value={query} onChange={event=>setQuery(event.target.value)} placeholder="Nombre, código o barras…"/></Field>
   <Field label={`Categoría para la ${nounLabel}`}><select value={category} onChange={event=>setCategory(event.target.value)}><option value="">Todas las categorías</option>{categories.map(name=><option key={name} value={name}>{name}</option>)}</select></Field>
   <Field label={`Proveedor para la ${nounLabel}`}><select value={supplierId} onChange={event=>setSupplierId(event.target.value)}><option value="">Todos los proveedores</option><option value="__none__">Sin proveedor</option>{suppliers.map(supplier=><option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}</select></Field>
  </div>
  <div className="bulk-price-results"><span>{visible.length} coincidencia{visible.length===1?'':'s'} · {selectedIds.length} seleccionados en total</span><div className="actions"><button type="button" className="secondary" disabled={!visibleUnselected.length||selectedIds.length+visibleUnselected.length>1000} onClick={selectVisible}>Seleccionar resultados</button><button type="button" className="secondary" disabled={!visibleSelected.length} onClick={clearVisible}>Quitar resultados</button></div></div>
  {selectedIds.length+visibleUnselected.length>1000&&<p className="negative">La selección completa supera el máximo de 1000 productos. Acota los filtros o quita productos seleccionados.</p>}
  <div className="bulk-price-products" role="group" aria-label="Productos para la subida">
   {visible.length===0?<p className="muted">No hay productos que coincidan con los filtros.</p>:visible.map(product=><label key={product.id} className="bulk-price-product"><input type="checkbox" checked={selectedIds.includes(product.id)} disabled={!selectedIds.includes(product.id)&&selectedIds.length>=1000} onChange={()=>toggle(product.id)}/><span><b>{product.name}</b><small>{product.code}{product.active===0?' · Inactivo':''}{field==='cash_price'&&product.cash_price==null?' · Sin precio en efectivo configurado':''}</small></span></label>)}
  </div>
  {selection.length>0&&<div className="bulk-price-selection" aria-label="Selección actual"><strong>Seleccionados:</strong>{selection.map(product=><button key={product.id} type="button" className="secondary" onClick={()=>toggle(product.id)} aria-label={`Quitar ${product.name}`}>{product.name} ×</button>)}</div>}
  <div className="price-adjust-fields">
   <Field label="Tipo de ajuste masivo"><select value={direction} onChange={event=>{invalidate();setDirection(event.target.value as 'increase'|'decrease');}}><option value="increase">Subir</option><option value="decrease">Bajar</option></select></Field>
   <Field label={`Importe a ${actionLabel}`}><select value={field} onChange={event=>{invalidate();setField(event.target.value as 'cost'|'price'|'cash_price');}}><option value="price">Precio de venta</option><option value="cash_price">Precio en efectivo</option><option value="cost">Coste</option></select></Field>
   <Field label={`Porcentaje de ${nounLabel}`} hint="Positivo; coma y hasta seis decimales"><input inputMode="decimal" value={percentage} onChange={event=>{invalidate();setPercentage(event.target.value);}} placeholder="Ej. 10,5"/></Field>
  </div>
  {missingCash&&<p className="negative">Quita de la selección los productos sin precio en efectivo configurado.</p>}
  {selectedIds.length>1000&&<p className="negative">Selecciona como máximo 1000 productos por operación.</p>}
  <div className="price-adjust-actions"><button type="button" className="secondary" disabled={loading||selectedIds.length===0||selectedIds.length>1000||!percentage.trim()||!!missingCash} onClick={()=>void requestPreview()}>{loading?'Calculando…':'Ver vista previa'}</button>{preview&&<button type="button" className="link" onClick={invalidate}>Cancelar vista previa</button>}</div>
  {error&&<p role="alert" className="negative">{error}</p>}
  {preview&&<div className="bulk-price-preview" role="status"><h3>Vista previa · {preview.items.length} producto{preview.items.length===1?'':'s'}</h3><p>{preview.direction==='decrease'?'Bajada':'Subida'} del {preview.percentage}% en {fieldLabel}. Revisa los importes actuales y propuestos en {preview.currency}.</p><div className="bulk-price-preview-list"><Table headers={['Producto','Actual','Propuesto']} rows={preview.items.map(item=>[<>{item.name}<small className="block muted">{item.code}</small></>,`${exact(item.original_cents)} ${preview.currency}`,`${exact(item.new_cents)} ${preview.currency}`])}/></div><button type="button" onClick={()=>void apply()}>Aplicar {preview.direction==='decrease'?'bajada':'subida'} a {preview.items.length} producto{preview.items.length===1?'':'s'}</button></div>}
 </section>;
}
function ProductPriceValues({product,money,showCost=false}:{product:Row;money:(cents:number)=>string;showCost?:boolean}){
 return <div className="product-price-values"><span>Venta: {money(product.price)}</span><span>Efectivo: {product.cash_price==null?`${money(product.price)} (usa venta)`:money(product.cash_price)}</span>{showCost&&<span>Coste: {money(product.cost)}</span>}</div>;
}
function ProductSupplier({product,suppliers}:{product:Row;suppliers:Row[]}){const name=suppliers?.find(supplier=>supplier.id===product.supplier_id)?.name;return name?<small className="block muted">Proveedor: {name}</small>:null;}
const PRODUCT_DELETE_SELECTION_LIMIT=10_000;
const productDeleteBlockReason=(reason:string|null)=>({frequent:'Producto frecuente',sale:'Tiene ventas',delivery:'Tiene envíos',receipt:'Tiene recepciones',movement:'Tiene movimientos de inventario'} as Record<string,string>)[reason||'']||reason||'Motivo no especificado';
function AdminCatalog({data,money,onEdit,run}:{data:Snapshot;money:(cents:number)=>string;onEdit:(product:Row)=>void;run:Props['run']}){
 const [query,setQuery]=useState(''),[category,setCategory]=useState(''),[supplierId,setSupplierId]=useState('');
 const [page,setPage]=useState(0),[pageSize,setPageSize]=useState(25),[selectedIds,setSelectedIds]=useState<string[]>([]);
 const [deletePreview,setDeletePreview]=useState<ProductDeletePreview|null>(null),[deleteError,setDeleteError]=useState(''),[previewLoading,setPreviewLoading]=useState(false),[confirmingDelete,setConfirmingDelete]=useState(false);
 const deleteVersion=useRef(0),deleteConfirming=useRef(false);
 useEffect(()=>()=>{deleteVersion.current++;},[]);
 const selected=new Set(selectedIds);
 const search=query.trim().toLocaleLowerCase('es');
 const categories=[...new Set(data.products.map(product=>String(product.category||'')).filter(Boolean))].sort((a,b)=>a.localeCompare(b,'es'));
 const filtered=data.products.filter(product=>(!search||[product.name,product.code,product.barcode].some(value=>String(value||'').toLocaleLowerCase('es').includes(search)))&&(!category||product.category===category)&&(!supplierId||(supplierId==='__none__'?!product.supplier_id:product.supplier_id===supplierId)));
 const unselectedResults=filtered.filter(product=>!selected.has(product.id));
 const selectionOverLimit=selectedIds.length+unselectedResults.length>PRODUCT_DELETE_SELECTION_LIMIT;
 const totalPages=Math.max(1,Math.ceil(filtered.length/pageSize));
 const currentPage=Math.min(page,totalPages-1);
 const start=currentPage*pageSize;
 const visible=filtered.slice(start,start+pageSize);
 useEffect(()=>{if(page>=totalPages)setPage(totalPages-1);},[page,totalPages]);
 const invalidateDeletePreview=()=>{deleteVersion.current++;setDeletePreview(null);setDeleteError('');setPreviewLoading(false);};
 const toggle=(id:string)=>{invalidateDeletePreview();setSelectedIds(previous=>previous.includes(id)?previous.filter(value=>value!==id):previous.length<PRODUCT_DELETE_SELECTION_LIMIT?[...previous,id]:previous);};
 const selectResults=()=>{if(!unselectedResults.length||selectionOverLimit)return;invalidateDeletePreview();setSelectedIds(previous=>[...previous,...unselectedResults.map(product=>product.id)]);};
 const clearSelection=()=>{invalidateDeletePreview();setSelectedIds([]);};
 const requestDeletePreview=async()=>{
  const version=++deleteVersion.current;
  setDeletePreview(null);setDeleteError('');setPreviewLoading(true);
  try{
   const result=await invoke<ProductDeletePreview>('action',{kind:'product_delete_preview',payload:{product_ids:selectedIds}});
   if(deleteVersion.current===version)setDeletePreview(result);
  }catch(error){if(deleteVersion.current===version)setDeleteError(String(error));}
  finally{if(deleteVersion.current===version)setPreviewLoading(false);}
 };
 const blockedDeleteItems=deletePreview?.items.filter(item=>!item.eligible)||[];
 const eligibleDeleteCount=deletePreview?.items.filter(item=>item.eligible).length||0;
 const confirmDelete=async()=>{
  if(!deletePreview||blockedDeleteItems.length||deleteConfirming.current)return;
  const version=deleteVersion.current;
  const count=deletePreview.items.length;
  deleteConfirming.current=true;setConfirmingDelete(true);
  try{
   const approved=await confirm(`¿Borrar definitivamente ${count} producto${count===1?'':'s'}? Esta acción no se puede deshacer.`,{title:'Confirmar borrado de productos',kind:'warning'});
   if(deleteVersion.current!==version)return;
   if(!approved){invalidateDeletePreview();return;}
   const result=await run('product_delete_confirm',{product_ids:deletePreview.items.map(item=>item.product_id)},'Productos borrados.');
   invalidateDeletePreview();
   if(result)setSelectedIds([]);
  }catch(error){if(deleteVersion.current===version){invalidateDeletePreview();setDeleteError(String(error));}}
  finally{deleteConfirming.current=false;setConfirmingDelete(false);}
 };
 return <section className="panel" aria-label="Catálogo de productos">
  <div className="panel-title"><h2>Tu catálogo <span className="count">{data.products.length}</span></h2><input className="search" aria-label="Buscar productos" value={query} onChange={event=>{setQuery(event.target.value);setPage(0);}} placeholder="Buscar nombre, código o barras…"/></div>
  <div className="catalog-selection-filters"><Field label="Categoría del catálogo"><select value={category} onChange={event=>{setCategory(event.target.value);setPage(0);}}><option value="">Todas las categorías</option>{categories.map(name=><option key={name} value={name}>{name}</option>)}</select></Field><Field label="Proveedor del catálogo"><select value={supplierId} onChange={event=>{setSupplierId(event.target.value);setPage(0);}}><option value="">Todos los proveedores</option><option value="__none__">Sin proveedor</option>{data.suppliers.map(supplier=><option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}</select></Field></div>
  <div className="catalog-selection-actions"><span>{filtered.length} coincidencia{filtered.length===1?'':'s'} · {selectedIds.length} seleccionados en total</span><div className="actions"><button type="button" className="secondary" disabled={!unselectedResults.length||selectionOverLimit} onClick={selectResults}>Seleccionar resultados</button><button type="button" className="secondary" disabled={!selectedIds.length} onClick={clearSelection}>Quitar selección</button><button type="button" className="secondary" disabled={!selectedIds.length||previewLoading} onClick={()=>void requestDeletePreview()}>{previewLoading?'Comprobando…':'Revisar borrado'}</button></div></div>
  {selectionOverLimit&&<p className="negative catalog-selection-limit">La selección completa supera el máximo de 10.000 productos. Acota los filtros o quita productos seleccionados.</p>}
  {deleteError&&<p role="alert" className="negative catalog-delete-error">{deleteError}</p>}
  {deletePreview&&<div className="catalog-delete-preview" role="region" aria-label="Vista previa del borrado"><h3>Vista previa del borrado</h3><p>{blockedDeleteItems.length?`No se borrará ningún producto de esta selección. ${eligibleDeleteCount} elegible${eligibleDeleteCount===1?'':'s'} y ${blockedDeleteItems.length} bloqueado${blockedDeleteItems.length===1?'':'s'}.`:`Se borrarán ${eligibleDeleteCount} producto${eligibleDeleteCount===1?'':'s'}.`}</p>{blockedDeleteItems.length>0&&<><p>Productos bloqueados:</p><ul>{blockedDeleteItems.map(item=><li key={item.product_id}><b>{item.name}</b> ({item.code}): {productDeleteBlockReason(item.block_reason)}</li>)}</ul></>}<div className="actions">{blockedDeleteItems.length===0&&<button type="button" disabled={confirmingDelete} onClick={()=>void confirmDelete()}>Borrar definitivamente {eligibleDeleteCount} producto{eligibleDeleteCount===1?'':'s'}</button>}<button type="button" className="secondary" onClick={invalidateDeletePreview}>Cancelar vista previa</button></div></div>}
  <Table headers={['Producto','Código / barras','Categoría','Importes','Existencias','','Seleccionar']} rows={visible.map(product=>[<><b>{product.name}</b><ProductSupplier product={product} suppliers={data.suppliers}/></>,<>{product.code}<small className="block muted">{product.barcode||'Sin código de barras'}</small></>,product.category||'—',<ProductPriceValues product={product} money={money} showCost/>,<span className={'tag '+(product.stock?'green':'amber')}>{quantity(product.stock)} {product.unit}</span>,<button className="link" onClick={()=>{onEdit(product);window.scrollTo({top:0,behavior:'smooth'});}}>Editar</button>,<label className="catalog-product-checkbox"><input type="checkbox" aria-label={`Seleccionar ${product.name} (${product.code})`} checked={selected.has(product.id)} disabled={!selected.has(product.id)&&selectedIds.length>=PRODUCT_DELETE_SELECTION_LIMIT} onChange={()=>toggle(product.id)}/></label>])}/>
  <div className="history-pagination local-pagination"><span>Página {currentPage+1} de {totalPages} · {filtered.length} resultado{filtered.length===1?'':'s'}</span><label>Productos por página <select value={pageSize} onChange={event=>{setPageSize(Number(event.target.value));setPage(0);}}><option value={25}>25</option><option value={50}>50</option><option value={100}>100</option></select></label><button type="button" className="secondary" disabled={currentPage===0} onClick={()=>setPage(currentPage-1)}>Anterior</button><button type="button" className="secondary" disabled={currentPage>=totalPages-1} onClick={()=>setPage(currentPage+1)}>Siguiente</button></div>
 </section>;
}
function Products({data,run,money}:Props){const [edit,setEdit]=useState<Row|null>(null);return <><section className="panel product-form"><h2>{edit?'Editar producto':'Nuevo producto'}</h2><form key={edit?.id||'new'} onSubmit={async e=>{const f=e.currentTarget;const v=formData(e);if(await run('product_save',{...v,id:edit?.id||''})){setEdit(null);f.reset();}}}><div className="form-grid"><Field label="Nombre"><input name="name" required defaultValue={edit?.name} placeholder="Ej. Alimento adulto 3 kg"/></Field><Field label="Código interno"><input name="code" required defaultValue={edit?.code} placeholder="Ej. ALI-001"/></Field><Field label="Código de barras"><input name="barcode" defaultValue={edit?.barcode} placeholder="Conserva los ceros iniciales"/></Field><Field label="Categoría"><input name="category" defaultValue={edit?.category} placeholder="Ej. Alimentación"/></Field><Field label="Proveedor de referencia"><select name="supplier_id" defaultValue={edit?.supplier_id||''}><option value="">Sin proveedor</option>{data.suppliers?.map(supplier=><option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}</select></Field><Field label="Precio de venta" hint="Dos decimales, separados por coma"><input name="price" inputMode="decimal" required defaultValue={edit?exact(edit.price):'0,00'}/></Field><Field label="Precio en efectivo" hint="Opcional; vacío usa el precio de venta"><input name="cash_price" inputMode="decimal" defaultValue={edit?.cash_price==null?'':exact(edit.cash_price)} placeholder="Opcional"/></Field><Field label="Precio especial" hint="Opcional; habilita esta modalidad en pagos no efectivo"><input name="special_price" inputMode="decimal" defaultValue={edit?.special_price==null?'':exact(edit.special_price)} placeholder="Opcional"/></Field><Field label="Coste"><input name="cost" inputMode="decimal" required defaultValue={edit?exact(edit.cost):'0,00'}/></Field><Field label="Mínimo de stock" hint="Opcional; kg hasta tres decimales, unidades enteras"><input name="stock_minimum" inputMode="decimal" defaultValue={edit?.stock_minimum==null?'':quantity(edit.stock_minimum)} placeholder="Desactivado"/></Field><Field label="Unidad de venta"><select name="unit" defaultValue={edit?.unit||'unidad'}><option value="unidad">Unidad entera</option><option value="kg">Kilogramo (pasos de 0,001 kg)</option></select></Field></div><div className="actions"><button type="submit">{edit?'Guardar cambios':'＋ Crear producto'}</button>{edit&&<button className="secondary" type="button" onClick={()=>setEdit(null)}>Cancelar</button>}<small>Las existencias se registran en Inventario.</small></div></form>{edit&&<ProductPercentageAdjustment key={`percentage-${edit.id}`} productId={edit.id} run={run} onApplied={()=>setEdit(null)}/>}</section><BatchPercentageAdjustment products={data.products} suppliers={data.suppliers} run={run}/><AdminCatalog data={data} money={money!} onEdit={setEdit} run={run}/></>}
function InventoryMovementHistory({movements}:{movements:Row[]}){
 const [page,setPage]=useState(0),[pageSize,setPageSize]=useState(25);
 const totalPages=Math.max(1,Math.ceil(movements.length/pageSize));
 const currentPage=Math.min(page,totalPages-1);
 const visible=movements.slice(currentPage*pageSize,(currentPage+1)*pageSize);
 useEffect(()=>{if(page>=totalPages)setPage(totalPages-1);},[page,totalPages]);
 return <section className="panel" aria-label="Historial de inventario"><h2>Historial de inventario</h2><p>Hasta 500 movimientos recientes del snapshot. Los anteriores se conservan en la base de datos.</p><Table headers={['Fecha','Producto','Tipo','Cantidad','Motivo']} rows={visible.map(m=>[date(m.created_at),m.name,<span className="tag">{businessLabel(m.kind)}</span>,<b className={m.quantity>0?'positive':'negative'}>{m.quantity>0?'+':''}{quantity(m.quantity)}</b>,m.reason])}/><div className="history-pagination local-pagination"><span>Página {currentPage+1} de {totalPages} · {movements.length} movimientos cargados del snapshot</span><label>Movimientos por página <select value={pageSize} onChange={event=>{setPageSize(Number(event.target.value));setPage(0);}}><option value={25}>25</option><option value={50}>50</option><option value={100}>100</option></select></label><button type="button" className="secondary" disabled={currentPage===0} onClick={()=>setPage(currentPage-1)}>Anterior</button><button type="button" className="secondary" disabled={currentPage>=totalPages-1} onClick={()=>setPage(currentPage+1)}>Siguiente</button></div></section>;
}
function Inventory({data,run}:Props){
 const [tab,setTab]=useState<'Movimientos'|'Capital'>('Movimientos');
 const [supplierFilter,setSupplierFilter]=useState('all');
 const [productId,setProductId]=useState('');
 const visibleProducts=data.products.filter(product=>supplierFilter==='all'||(supplierFilter==='none'?!product.supplier_id:product.supplier_id===supplierFilter.slice('supplier:'.length)));
 const visibleProductId=visibleProducts.some(product=>product.id===productId)?productId:'';
 useEffect(()=>{if(productId&&!visibleProductId)setProductId('');},[productId,visibleProductId]);
 return <><div className="inventory-tabs" role="tablist" aria-label="Vistas de inventario">{(['Movimientos','Capital'] as const).map(name=><button type="button" role="tab" aria-selected={tab===name} className={tab===name?'selected':''} key={name} onClick={()=>setTab(name)}>{name==='Capital'?'Capital en existencias':name}</button>)}</div>{tab==='Capital'?<section className="panel inventory-capital" role="tabpanel"><span className="tag green">VALOR A COSTE ACTUAL</span><h2>Capital en existencias</h2><strong>{exactMoney(data.inventory_capital,data.config.currency)}</strong><p>Coste unitario actual por stock disponible. Incluye productos activos e inactivos con stock superior a cero.</p></section>:<><section className="panel stock-form"><h2>Registrar movimiento</h2><p>Para corregir existencias, introduce la diferencia. Ejemplo: si hay 8 y deben quedar 6, ajusta −2.</p><form onSubmit={async e=>{const f=e.currentTarget;const v=formData(e);if(await run('stock_adjust',v,'Movimiento registrado en el historial')){f.reset();setProductId('');}}}><div className="form-grid"><Field label="Proveedor de referencia"><select value={supplierFilter} onChange={e=>setSupplierFilter(e.target.value)}><option value="all">Todos los proveedores</option>{data.suppliers.map(supplier=><option key={supplier.id} value={`supplier:${supplier.id}`}>{supplier.name}</option>)}<option value="none">Sin proveedor</option></select></Field><Field label="Producto"><select name="product_id" value={visibleProductId} onChange={e=>setProductId(e.target.value)} required><option value="">Seleccionar…</option>{visibleProducts.map(p=><option key={p.id} value={p.id}>{p.name} · {quantity(p.stock)} {p.unit}</option>)}</select></Field><Field label="Movimiento"><select name="kind"><option value="entrada">Entrada de mercadería</option><option value="ajuste">Ajuste (+ o −)</option></select></Field><Field label="Cantidad" hint="Hasta tres decimales para kg; usa coma"><input name="quantity" required placeholder="Ej. 10 o −0,250"/></Field><Field label="Motivo"><input name="reason" required placeholder="Ej. Recepción del proveedor"/></Field></div><button>Guardar movimiento</button></form></section><InventoryMovementHistory movements={data.movements}/></>}</>}
function DeliveryForm({cart,payment,currency,run,linePrice,onCreated}:{cart:Row[];payment:string;currency:string;run:Props['run'];linePrice:(line:Row)=>number|null;onCreated:()=>void}){
 const [error,setError]=useState(''),[saving,setSaving]=useState(false),[created,setCreated]=useState<string|null>(null);
 const sending=useRef(false);
 const submit=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  if(sending.current)return;
  const form=event.currentTarget;
  const values=new FormData(form);
  const fields=['customer_name','customer_surname','customer_address','customer_phone','delivery_date','delivery_slot'] as const;
  const labels=['nombre','apellido','dirección','teléfono','fecha de entrega','franja de entrega'];
  const payload=Object.fromEntries(fields.map(field=>[field,String(values.get(field)||'').trim()]));
  const missing=fields.findIndex(field=>!payload[field]);
  if(missing>=0){setError(`Completa el campo ${labels[missing]}.`);return;}
  if(!currency){setError('Selecciona la moneda de la tienda antes de crear el envío.');return;}
  if(!cart.length){setError('Añade al menos un producto al envío.');return;}
  for(const line of cart){
   const amount=fixed(line.quantity,3);
   if(amount===null||amount<=0n||(line.unit==='unidad'&&amount%1000n!==0n)||amount>BigInt(line.stock)){
    setError(`Revisa la cantidad y las existencias de ${line.name}.`);return;
   }
   if(linePrice(line)==null){setError(`Revisa el precio de ${line.name}.`);return;}
  }
  setError('');setCreated(null);sending.current=true;setSaving(true);
  try{
   const result=await run('delivery_create',{
    ...payload,payment_method:payment,
    lines:cart.map(line=>({product_id:line.product_id,quantity:line.quantity,price_mode:line.price_mode})),
   },'Envío guardado. El cobro queda pendiente; no se registró una venta ni un ingreso.');
   if(result){setCreated(String(result.id));form.reset();onCreated();}
  }finally{sending.current=false;setSaving(false);}
 };
 return <form className="delivery-form" noValidate onSubmit={submit} onChange={()=>setError('')}>
  <h3>Datos de entrega</h3>
  <p>El envío descontará existencias al guardarse. El cobro quedará pendiente.</p>
  <div className="form-grid two">
   <Field label="Nombre"><input name="customer_name" autoComplete="given-name" required/></Field>
   <Field label="Apellido"><input name="customer_surname" autoComplete="family-name" required/></Field>
   <Field label="Dirección de entrega"><input name="customer_address" autoComplete="street-address" required/></Field>
   <Field label="Teléfono"><input name="customer_phone" type="tel" autoComplete="tel" required/></Field>
   <Field label="Fecha de entrega"><input name="delivery_date" type="date" required/></Field>
   <Field label="Franja de entrega"><input name="delivery_slot" required/></Field>
  </div>
  {error&&<div className="notice error" role="alert">{error}</div>}
  {created&&<div className="notice success" role="status">Envío {created.slice(0,8)} creado. Pago pendiente.</div>}
  <button className="full" type="submit" disabled={saving||!cart.length||!currency}>{saving?'Guardando envío…':'Guardar venta con envío'}</button>
 </form>;
}
function Sales({data,run,money,current,employee=false}:{data:Snapshot|EmployeeSnapshot;run:Props['run'];money:(n:number)=>string;current?:Row;employee?:boolean}){const [cart,setCart]=useState<Row[]>([]),[payment,setPayment]=useState('efectivo'),[sale,setSale]=useState<Row|null>(null),[returns,setReturns]=useState<Record<string,string>>({});const [deliveryMode,setDeliveryMode]=useState(false);const [search,setSearch]=useState('');const [fromDate,setFromDate]=useState(''),[toDate,setToDate]=useState(''),[page,setPage]=useState(0),[history,setHistory]=useState<SalesHistory|null>(null),[historyLoading,setHistoryLoading]=useState(true),[historyError,setHistoryError]=useState(''),[historyRefresh,setHistoryRefresh]=useState(0);
 useEffect(()=>{let active=true;setHistoryLoading(true);setHistoryError('');if(fromDate&&toDate&&fromDate>toDate){setHistory(null);setHistoryLoading(false);return()=>{active=false;};}invoke<SalesHistory>('action',{kind:'sales_history',payload:{from_date:fromDate,to_date:toDate,start_utc:utcBoundary(fromDate),end_utc:utcBoundary(toDate,true),page,page_size:50}}).then(result=>{if(active)setHistory(result);}).catch(error=>{if(active){setHistoryError(String(error));setHistory(null);}}).finally(()=>{if(active)setHistoryLoading(false);});return()=>{active=false;}},[fromDate,toDate,page,historyRefresh]);
 const quickIds: string[]=employee?(data as EmployeeSnapshot).quick_product_ids||[]:Array.isArray((data as Snapshot).config.quick_product_ids)?(data as Snapshot).config.quick_product_ids:[];
 const quickProducts=quickIds.map(id=>data.products.find(product=>product.id===id)).filter((product):product is Row=>Boolean(product));
 const canAdd=(product:Row)=>!cart.some(line=>line.product_id===product.id)&&(!employee||(product.active===1&&product.stock>0));
 const canAddQuick=(product:Row)=>product.active===1&&product.stock>0&&!cart.some(line=>line.product_id===product.id);
 const addProduct=(product:Row)=>{
  if(!canAdd(product))return;
  setCart(current=>current.some(line=>line.product_id===product.id)?current:[...current,{product_id:product.id,name:product.name,unit:product.unit,stock:product.stock,sale_price:product.price,cash_price:product.cash_price,special_price:product.special_price,price_mode:payment==='efectivo'?'efectivo':'venta',quantity:'1'}]);
 };
 const linePrice=(l:Row)=>payment==='efectivo'?(l.cash_price??l.sale_price):(l.price_mode==='especial'?l.special_price:l.sale_price);
 const total=cart.reduce((n,l)=>{const q=fixed(l.quantity,3),price=linePrice(l);return n+(q!==null&&price!=null?(BigInt(price)*q+500n)/1000n:0n);},0n);
 return <><div className="sale-mode" role="group" aria-label="Tipo de venta"><button type="button" className={!deliveryMode?"selected":""} aria-pressed={!deliveryMode} onClick={()=>setDeliveryMode(false)}>Venta normal</button><button type="button" className={deliveryMode?"selected":""} aria-pressed={deliveryMode} onClick={()=>setDeliveryMode(true)}>Venta con envío</button></div><div className="columns sale-columns"><section className="panel"><h2>Preparar venta</h2>{quickProducts.length>0&&<div className="quick-sale"><h3>Productos frecuentes</h3><div className="quick-sale-grid">{quickProducts.map(product=><button key={product.id} type="button" disabled={!canAddQuick(product)} onClick={()=>addProduct(product)}><b>{product.name}</b><small>{product.active!==1?'Inactivo':product.stock<=0?'Agotado':cart.some(line=>line.product_id===product.id)?'En el carrito':`${quantity(product.stock)} ${product.unit} disponibles`}</small></button>)}</div></div>}<input className="full" aria-label="Buscar producto para venta" placeholder="Nombre, código o código de barras…" value={search} onChange={e=>setSearch(e.target.value)}/><div className="product-picker">{data.products.filter(p=>(p.name+p.code+(p.barcode||'')).toLowerCase().includes(search.toLowerCase())).map(p=><button type="button" className="product-choice" key={p.id} disabled={!canAdd(p)} onClick={()=>addProduct(p)}><span><b>{p.name}</b><small>{p.code} · {quantity(p.stock)} {p.unit} disponibles</small></span><strong>{money!(payment==='efectivo'?(p.cash_price??p.price):p.price)} ＋</strong></button>)}</div></section><section className="panel"><h2>Venta actual</h2>{!cart.length?<Empty>Selecciona productos para comenzar.</Empty>:cart.map(l=><div className="cart-line" key={l.product_id}><span><b>{l.name}</b><small>{linePrice(l)==null?'—':money!(linePrice(l)!)} / {l.unit}</small>{payment!=='efectivo'&&!employee&&<select aria-label={'Modalidad de precio para '+l.name} value={l.price_mode} onChange={e=>setCart(cart.map(x=>x===l?{...l,price_mode:e.target.value}:x))}><option value="venta">Precio de venta · {money!(l.sale_price)}</option>{l.special_price!=null&&<option value="especial">Precio especial · {money!(l.special_price)}</option>}</select>}</span><input aria-label={'Cantidad de '+l.name} value={l.quantity} onChange={e=>setCart(cart.map(x=>x===l?{...l,quantity:e.target.value}:x))}/><button type="button" className="link" aria-label={'Quitar '+l.name} onClick={()=>setCart(cart.filter(x=>x!==l))}>×</button></div>)}<Field label="Forma de pago"><select value={payment} onChange={e=>{const next=e.target.value;setPayment(next);setCart(cart.map(l=>({...l,price_mode:next==='efectivo'?'efectivo':l.price_mode==='efectivo'?'venta':l.price_mode})));}}><option value="efectivo">Efectivo</option><option value="transferencia">Transferencia</option><option value="tarjeta_debito">Tarjeta de débito</option><option value="tarjeta_credito">Tarjeta de crédito</option></select></Field><div className="sale-total"><span>{deliveryMode?"Total previsto":"Total"}</span><strong>{total<=BigInt(Number.MAX_SAFE_INTEGER)?money!(Number(total)):'Fuera de rango'}</strong></div>{deliveryMode?<DeliveryForm cart={cart} payment={payment} currency={data.config.currency} run={run} linePrice={linePrice} onCreated={()=>setCart([])}/>:<button className="full" disabled={!cart.length||cart.some(l=>linePrice(l)==null)||!current||!data.config.currency} onClick={async()=>{if(await run('sale',{payment,lines:cart.map(l=>({product_id:l.product_id,quantity:l.quantity,price_mode:l.price_mode}))},'Venta registrada. El stock y la caja están actualizados.')){setCart([]);setHistoryRefresh(value=>value+1);}}}>Confirmar venta</button>}{!deliveryMode&&!current&&<small className="negative block">{employee?'Pide al Admin que abra un turno antes de vender.':'Abre la caja para registrar una venta.'}</small>}{!deliveryMode&&<small className="block muted">Registro interno de venta. No es una factura fiscal.</small>}</section></div><section className="panel"><div className="panel-title"><h2>{employee?'Historial de ventas':'Ventas y devoluciones'}</h2><span className="count">{history?history.total:'—'} resultados</span></div><div className="history-filters"><Field label="Fecha inicial"><input type="date" value={fromDate} max={toDate||undefined} onChange={e=>{setFromDate(e.target.value);setPage(0);}}/></Field><Field label="Fecha final"><input type="date" value={toDate} min={fromDate||undefined} onChange={e=>{setToDate(e.target.value);setPage(0);}}/></Field><button type="button" className="secondary" onClick={()=>{setFromDate('');setToDate('');setPage(0);}}>Quitar fechas</button><span>Consulta el historial por páginas de 50 ventas.</span></div>{fromDate&&toDate&&fromDate>toDate&&<div className="notice error" role="alert">La fecha inicial no puede ser posterior a la fecha final.</div>}{historyError&&<div className="notice error" role="alert">No se pudo cargar el historial: {historyError}</div>}{historyLoading?<div className="empty"><p>Cargando historial…</p></div>:historyError?null:<><Table headers={['Fecha','Referencia','Pago','Total','Estado','']} rows={(history?.sales||[]).map(s=>{const lines=(history?.sale_lines||[]).filter(l=>l.sale_id===s.id);const returned=lines.reduce((n,l)=>n+l.returned,0);return [date(s.created_at),s.id.slice(0,8),businessLabel(s.payment),money!(s.total),returned===0?'Registrada':lines.every(l=>l.returned===l.quantity)?'Devuelta / anulada':'Devolución parcial',<button className="link" onClick={()=>{setSale(s);setReturns({});}}>Ver / devolver</button>];})}/><div className="history-pagination"><span>{history?.total?`Página ${page+1} de ${Math.ceil(history.total/50)}`:'Sin ventas'}</span><button type="button" className="secondary" disabled={page===0||historyLoading} onClick={()=>setPage(page-1)}>Anterior</button><button type="button" className="secondary" disabled={!history||((page+1)*50>=history.total)||historyLoading} onClick={()=>setPage(page+1)}>Siguiente</button></div></>}</section>
 {sale&&<section className="panel"><div className="panel-title"><h2>Venta {sale.id.slice(0,8)}</h2><button className="link" onClick={()=>setSale(null)}>Cerrar ×</button></div>{employee?<EmployeeReturnForm key={sale.id} sale={sale} lines={(history?.sale_lines||[]).filter(l=>l.sale_id===sale.id)} products={data.products} current={Boolean(current)} run={run} money={money} onSuccess={()=>setHistoryRefresh(value=>value+1)}/>:<form onSubmit={async e=>{const v=formData(e);const lines=Object.entries(returns).filter(([,q])=>q&&q!=='0').map(([line_id,quantity])=>({line_id,quantity}));if(await confirm('Se registrará la devolución en DoggyApp y se reintegrarán las unidades al inventario. Si la venta fue en efectivo, se registrará la salida de caja. ¿Confirmar?',{title:'Confirmar devolución',kind:'warning'})){if(await run('return',{...v,sale_id:sale.id,lines},'Devolución registrada sin borrar el historial')){setReturns({});setHistoryRefresh(value=>value+1);}}}}><Table headers={['Descripción al vender','Precio','Vendido','Ya devuelto','Devolver ahora']} rows={(history?.sale_lines||[]).filter(l=>l.sale_id===sale.id).map(l=>[l.description,money!(l.price),quantity(l.quantity),quantity(l.returned),<input aria-label={'Devolver '+l.description} value={returns[l.id]||''} placeholder="0" onChange={e=>setReturns({...returns,[l.id]:e.target.value})}/>])}/><Field label="Motivo de devolución o anulación"><input name="reason" required placeholder="Explica el motivo para conservarlo en el historial"/></Field><div className="actions"><button disabled={!current}>Confirmar devolución</button><button type="button" className="secondary" onClick={()=>setReturns(Object.fromEntries((history?.sale_lines||[]).filter(l=>l.sale_id===sale.id&&l.quantity>l.returned).map(l=>[l.id,inputQty(l.quantity-l.returned)])))}>Preparar anulación completa</button></div></form>}</section>}
 <section className="panel"><h2>Devoluciones de esta página</h2><p>La reversión corrige las existencias y, si corresponde, registra la compensación de efectivo. Los cierres anteriores se conservan.</p><Table headers={['Fecha','Venta','Autor','Cantidades','Motivo','Estado','']} rows={(history?.returns||[]).map(r=>{const quantities=(history?.return_lines||[]).filter(line=>line.return_id===r.id).map(line=>{const sold=(history?.sale_lines||[]).find(item=>item.id===line.sale_line_id);return `${sold?.description||'Producto'}: ${quantity(line.quantity)}`;}).join(' · ');return [date(r.created_at),r.sale_id.slice(0,8),r.author_username||'Sin autor registrado',quantities||'—',r.reason,r.status==='reversed'?`Revertida${r.reversed_by_username?' por '+r.reversed_by_username:''}`:'Registrada',r.can_undo===true&&r.within_undo_window===true&&r.status==='active'&&r.undo_authority===(employee?'author':'admin')?<ReturnUndoControl key={r.id} item={r} run={run} onRefresh={()=>setHistoryRefresh(value=>value+1)}/>:null];})}/></section></>}
function ReturnUndoControl({item,run,onRefresh}:{item:Row;run:Props['run'];onRefresh:()=>void}){
 const [reason,setReason]=useState('');
 const [error,setError]=useState('');
 const submit=async()=>{
  if(!reason.trim()){setError('Indica el motivo de la reversión.');return;}
  setError('');
  let approved=false;
  try{approved=await confirm('Se registrará la reversión, se retirarán las unidades devueltas del stock y se compensará la caja si corresponde. El cierre original se conservará. ¿Confirmar?',{title:'Revertir devolución',kind:'warning'});}
  catch{setError('No se pudo confirmar la reversión. Inténtalo de nuevo.');return;}
  if(!approved)return;
  const result=await run('return_undo',{return_id:item.id,reason:reason.trim()},'Devolución revertida. Historial y existencias actualizados.');
  if(result)setReason('');
  onRefresh();
 };
 return <div className="return-undo"><input aria-label={`Motivo de reversión ${item.id.slice(0,8)}`} value={reason} onChange={event=>{setReason(event.target.value);setError('');}} placeholder="Motivo de reversión"/><button type="button" className="secondary" onClick={()=>void submit()}>Revertir devolución</button>{error&&<small className="negative" role="alert">{error}</small>}</div>;
}
function EmployeeReturnForm({sale,lines,products,current,run,money,onSuccess}:{sale:Row;lines:Row[];products:Row[];current:boolean;run:Props['run'];money:(n:number)=>string;onSuccess:()=>void}){
 const [amounts,setAmounts]=useState<Record<string,string>>({});
 const [reason,setReason]=useState('');
 const [error,setError]=useState('');
 const available=lines.some(line=>line.quantity>line.returned);
 const submit=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();
  const selected:{line_id:string;quantity:string}[]=[];
  for(const line of lines){
   const value=(amounts[line.id]||'').trim();
   if(!value)continue;
   const parsed=fixed(value,3);
   const unit=products.find(product=>product.id===line.product_id)?.unit;
   if(parsed===null||parsed<=0n||parsed>BigInt(line.quantity-line.returned)||(unit==='unidad'&&parsed%1000n!==0n)){
    setError(`Revisa la cantidad de ${line.description}: debe ser positiva y no superar lo pendiente.`);return;
   }
   selected.push({line_id:line.id,quantity:value});
  }
  if(!selected.length){setError('Indica una cantidad para devolver.');return;}
  if(!reason.trim()){setError('Indica el motivo de la devolución.');return;}
  setError('');
  let approved=false;
  try{approved=await confirm('Se registrará la devolución en DoggyApp y se restaurarán las unidades al inventario. Si la venta fue en efectivo, se registrará la salida de caja. ¿Confirmar?',{title:'Confirmar devolución',kind:'warning'});}
  catch{setError('No se pudo confirmar la devolución. Inténtalo de nuevo.');return;}
  if(!approved)return;
  if(await run('return',{sale_id:sale.id,reason:reason.trim(),lines:selected},'Devolución registrada. Las existencias están actualizadas.')){
   setAmounts({});setReason('');setError('');onSuccess();
  }
 };
 return <form onSubmit={submit}><Table headers={['Descripción al vender','Precio','Vendido','Ya devuelto','Devolver ahora']} rows={lines.map(line=>[line.description,money(line.price),quantity(line.quantity),quantity(line.returned),<input aria-label={'Devolver '+line.description} value={amounts[line.id]||''} inputMode="decimal" placeholder="0" disabled={line.quantity<=line.returned} onChange={event=>{setAmounts({...amounts,[line.id]:event.target.value});setError('');}}/>])}/><Field label="Motivo de devolución"><input value={reason} onChange={event=>{setReason(event.target.value);setError('');}} placeholder="Explica el motivo para conservarlo en el historial"/></Field>{error&&<p className="negative" role="alert">{error}</p>}<div className="actions"><button type="submit" disabled={!current||!available}>Registrar devolución</button></div>{!current&&<small className="negative block">Abre una caja para registrar la devolución.</small>}</form>;
}
function Cash({data,run,money,current,total}:Props&{current?:CashSessionRow;total:number}){
 return <>
  <div className="stats"><article><span>Turno activo</span><strong>{current?shiftLabel(current.shift):'Sin turno'}</strong><small>{current?`${current.business_date} · abierto ${date(current.opened_at)}`:'Prepara un nuevo turno'}</small></article><article><span>Efectivo esperado</span><strong>{money!(total)}</strong><small>Fondo inicial + entradas − salidas</small></article></div>
  <CashControls current={current} run={run}/>
  <CashHistory sessions={data.cash_sessions} movements={data.cash_movements} money={money!}/>
 </>;
}
function CashHistory({sessions,movements,money}:{sessions:CashSessionRow[];movements:CashMovementRow[];money:(n:number)=>string}){const [page,setPage]=useState(0),[pageSize,setPageSize]=useState(5);const days=[...new Set(sessions.map(s=>s.business_date))].sort((a,b)=>b.localeCompare(a));const totalPages=Math.max(1,Math.ceil(days.length/pageSize));const currentPage=Math.min(page,totalPages-1);const visibleDays=days.slice(currentPage*pageSize,(currentPage+1)*pageSize);useEffect(()=>{if(page>=totalPages)setPage(totalPages-1);},[page,totalPages]);return <section className="panel" aria-label="Historial de caja"><h2>Historial diario por turno</h2><p>Sesiones y movimientos cargados en el snapshot; puede haber registros anteriores en la base de datos.</p>{days.length?visibleDays.map(day=><section className="cash-day" key={day}><h3>{new Date(`${day}T12:00:00`).toLocaleDateString('es-ES',{weekday:'long',day:'numeric',month:'long',year:'numeric'})}</h3><div className="cash-shifts">{(['manana','tarde'] as const).map(shift=>{const session=sessions.find(s=>s.business_date===day&&s.shift===shift);if(!session)return <section className="cash-shift" key={shift}><h4>{shiftLabel(shift)}</h4><Empty>Sin sesión para este turno.</Empty></section>;const events:[string,string,string,React.ReactNode,number][]=[['Apertura',session.opened_at,'Fondo inicial',money(session.opening),new Date(session.opened_at.replace(' ','T')+'Z').getTime()],...movements.filter(m=>m.session_id===session.id).map(m=>[m.kind,m.created_at,m.reason,money(m.amount),new Date(m.created_at.replace(' ','T')+'Z').getTime()] as [string,string,string,React.ReactNode,number])];if(session.closed_at)events.push(['Cierre',session.closed_at,`Esperado ${money(session.expected!)} · contado ${money(session.counted!)}`,<b className={session.counted===session.expected?'positive':'negative'}>{money(session.counted!-session.expected!)}</b>,new Date(session.closed_at.replace(' ','T')+'Z').getTime()]);events.sort((a,b)=>a[4]-b[4]);return <section className="cash-shift" key={shift}><div className="cash-shift-title"><h4>{shiftLabel(shift)}</h4><span className={'tag '+(session.closed_at?'':'green')}>{session.closed_at?'Cerrado':'Abierto'}</span></div><Table headers={['Operación','Hora','Detalle','Importe']} rows={events.map(([kind,at,detail,amount])=>[businessLabel(kind),date(at).split(', ').slice(-1)[0],detail,amount])}/></section>;})}</div></section>):<Empty>Aún no hay turnos en el historial.</Empty>}<div className="history-pagination local-pagination"><span>Página {currentPage+1} de {totalPages} · {days.length} días cargados del snapshot</span><label>Días por página <select value={pageSize} onChange={event=>{setPageSize(Number(event.target.value));setPage(0);}}><option value={5}>5</option><option value={10}>10</option><option value={20}>20</option></select></label><button type="button" className="secondary" disabled={currentPage===0} onClick={()=>setPage(currentPage-1)}>Anterior</button><button type="button" className="secondary" disabled={currentPage>=totalPages-1} onClick={()=>setPage(currentPage+1)}>Siguiente</button></div></section>}
function Suppliers({data,run}:Props){const[edit,setEdit]=useState<Row|null>(null);return <><section className="panel supplier-form"><h2>{edit?'Editar proveedor':'Nuevo proveedor'}</h2><form key={edit?.id||'new'} onSubmit={async e=>{const f=e.currentTarget;const v=formData(e);if(await run('supplier_save',{...v,id:edit?.id||''})){setEdit(null);f.reset();}}}><div className="form-grid"><Field label="Nombre"><input name="name" required defaultValue={edit?.name}/></Field><Field label="Teléfono"><input name="phone" defaultValue={edit?.phone}/></Field><Field label="Correo"><input type="email" name="email" defaultValue={edit?.email}/></Field><Field label="Notas"><input name="notes" defaultValue={edit?.notes}/></Field></div><div className="actions"><button>Guardar proveedor</button>{edit&&<button className="secondary" type="button" onClick={()=>setEdit(null)}>Cancelar</button>}</div></form></section><section className="panel"><h2>Agenda de proveedores</h2><Table headers={['Nombre','Teléfono','Correo','Notas','']} rows={data.suppliers.map(s=>[<b>{s.name}</b>,s.phone,s.email,s.notes,<button className="link" onClick={()=>setEdit(s)}>Editar</button>])}/></section></>}
const columns=[['name','Nombre *'],['code','Código interno *'],['barcode','Código de barras'],['category','Categoría'],['price','Precio de venta *'],['cash_price','Precio en efectivo'],['special_price','Precio especial'],['cost','Coste *'],['unit','Unidad (unidad / kg)'],['stock','Saldo inicial']];
function Importer({data,run,money}:Props){const[path,setPath]=useState(''),[sheets,setSheets]=useState<Row[]>([]),[sheet,setSheet]=useState(''),[mapping,setMapping]=useState<Row>({}),[separator,setSeparator]=useState(','),[width,setWidth]=useState('0'),[preview,setPreview]=useState<Row|null>(null),[report,setReport]=useState<Row|null>(null);
 const selected=sheets.find(s=>s.name===sheet);const invalidate=()=>setPreview(null);
 return <><div className="steps"><span className={!path?'selected':''}>1 <b>Selecciona el archivo</b></span><span className={path&&!preview?'selected':''}>2 <b>Relaciona las columnas</b></span><span className={preview?'selected':''}>3 <b>Revisa y confirma</b></span></div><div className="notice warn">Compatibilidad exacta con Nextar pendiente de validar con un archivo real. Usa una fila de encabezados y datos sin fórmulas.</div><section className="panel"><h2>1. Tu archivo de productos</h2><button className="secondary" onClick={async()=>{const p=await open({multiple:false,filters:[{name:'Archivos Excel',extensions:['xlsx','xls','xlsb']}]});if(typeof p==='string'){setPreview(null);setReport(null);const r=await run('excel_sheets',{path:p},'',false);if(r){setPath(p);setSheets(r.sheets);setSheet(r.sheets[0]?.name||'');setMapping({});}}}}>↥ Seleccionar Excel</button>{path&&<p className="path">{path}</p>}</section>
 {path&&<section className="panel"><h2>2. Indica qué contiene cada columna</h2><div className="form-grid"><Field label="Hoja"><select value={sheet} onChange={e=>{setSheet(e.target.value);setMapping({});invalidate();}}>{sheets.map(s=><option key={s.name}>{s.name}</option>)}</select></Field><Field label="Separador decimal en celdas de texto"><select value={separator} onChange={e=>{setSeparator(e.target.value);invalidate();}}><option value=",">Coma · 1.234,56</option><option value=".">Punto · 1,234.56</option></select></Field><Field label="Longitud de códigos de barras numéricos" hint="0 = rechazar números ambiguos. Los códigos en texto no cambian."><input value={width} onChange={e=>{setWidth(e.target.value);invalidate();}} inputMode="numeric"/></Field></div><div className="mapping-grid">{columns.map(([key,label])=><Field key={key} label={label}><select value={mapping[key]??-1} onChange={e=>{setMapping({...mapping,[key]:Number(e.target.value)});invalidate();}}><option value={-1}>No asignada</option>{selected?.headers.map((h:string,i:number)=><option key={i} value={i}>{i+1} · {h||'(sin título)'}</option>)}</select></Field>)}</div><p>El precio de venta y el coste son obligatorios. Los precios en efectivo y especial son opcionales y quedan vacíos si no se asignan. La unidad predeterminada es «unidad».</p><button disabled={['name','code','price','cost'].some(k=>mapping[k]==null||mapping[k]<0)||!/^\d+$/.test(width)} onClick={async()=>{const r=await run('excel_preview',{path,sheet,mapping,decimal_separator:separator,barcode_width:Number(width)},'',false);if(r){setPreview(r);setReport(null);}}}>Validar y ver vista previa →</button></section>}
 {preview&&<section className="panel"><h2>3. Revisa antes de guardar</h2><div className="summary-line"><span className="tag green">{preview.valid} filas válidas</span><span className="tag amber">{preview.invalid} filas con errores</span></div><p>Se crearán solo los productos válidos. Las filas con errores se omitirán y quedarán en el informe.</p><ImportRows rows={preview.rows} money={money!}/><button disabled={!preview.valid} onClick={async()=>{if(await confirm(`Se crearán ${preview.valid} productos y sus saldos iniciales. Se omitirán ${preview.invalid} filas con errores. ¿Importar?`,{title:'Confirmar importación',kind:'warning'})){const r=await run('excel_commit',{token:preview.token,confirmed:true},'Importación completada. El informe queda guardado.');if(r){setReport(preview);setPreview(null);}}}}>Importar {preview.valid} productos válidos</button></section>}
 {report&&<section className="panel"><h2>Informe de importación</h2><p>{report.filename} · {report.sheet} · {report.valid} productos · {report.invalid} filas omitidas</p><ImportRows rows={report.rows} money={money!}/></section>}
 <section className="panel"><h2>Importaciones anteriores</h2><Table headers={['Fecha','Archivo','Hoja','']} rows={data.imports.map(i=>[date(i.created_at),i.filename,i.sheet,<button className="link" onClick={()=>setReport(JSON.parse(i.report))}>Consultar informe</button>])}/></section></>}
function ImportRows({rows,money}:{rows:Row[];money:(n:number)=>string}){const[limit,setLimit]=useState(100);return <><Table headers={['Fila','Nombre','Código / barras','Venta','Efectivo','Especial','Coste','Saldo','Resultado']} rows={rows.slice(0,limit).map(r=>[r.row,r.product?.name||'—',r.product?<>{r.product.code}<small className="block">{r.product.barcode}</small></>:'—',r.product?money(r.product.price):'—',r.product?.cash_price==null?'—':money(r.product.cash_price),r.product?.special_price==null?'—':money(r.product.special_price),r.product?money(r.product.cost):'—',r.product?quantity(r.product.stock):'—',r.error?<span className="negative">{r.error}</span>:<span className="positive">Lista para importar</span>])}/>{rows.length>limit&&<button className="secondary" onClick={()=>setLimit(limit+100)}>Mostrar 100 filas más ({rows.length} en total)</button>}</>}
function QuickProductsSettings({data,run}:Props){
 const saved: string[]=Array.isArray(data.config.quick_product_ids)?data.config.quick_product_ids:[];
 const [ids,setIds]=useState<string[]>(saved);
 const [selection,setSelection]=useState('');
 const active=data.products.filter(product=>product.active===1);
 const move=(index:number,delta:number)=>{const next=[...ids];[next[index],next[index+delta]]=[next[index+delta],next[index]];setIds(next);};
 return <section className="panel"><h2>Productos frecuentes</h2><p>Elige hasta ocho productos activos. El orden se mostrará en Ventas para todos los usuarios.</p>
  <div className="quick-config-row"><Field label="Añadir producto"><select value={selection} onChange={event=>setSelection(event.target.value)} disabled={ids.length>=8}><option value="">Seleccionar…</option>{active.filter(product=>!ids.includes(product.id)).map(product=><option key={product.id} value={product.id}>{product.name} · {product.code}</option>)}</select></Field><button type="button" className="secondary" disabled={!selection||ids.length>=8} onClick={()=>{setIds([...ids,selection]);setSelection('');}}>Añadir</button></div>
  {ids.length?<ol className="quick-config-list">{ids.map((id,index)=>{const product=data.products.find(item=>item.id===id);return <li key={id}><span className="quick-config-name"><span className="quick-config-position">{index+1}</span>{product?.name||`Producto no disponible (${id})`}</span><div className="quick-config-actions"><button type="button" className="secondary" aria-label={`Subir ${product?.name||id}`} disabled={index===0} onClick={()=>move(index,-1)}>↑</button><button type="button" className="secondary" aria-label={`Bajar ${product?.name||id}`} disabled={index===ids.length-1} onClick={()=>move(index,1)}>↓</button><button type="button" className="secondary" aria-label={`Quitar ${product?.name||id}`} onClick={()=>setIds(ids.filter(item=>item!==id))}>Quitar</button></div></li>;})}</ol>:<p className="muted">No hay productos frecuentes guardados.</p>}
  <p className="muted" role="status">{saved.length?`${saved.length} guardados en esta tienda`:'Ninguno guardado'}{JSON.stringify(ids)!==JSON.stringify(saved)?' · cambios pendientes':''}</p>
  <button type="button" disabled={JSON.stringify(ids)===JSON.stringify(saved)||ids.some(id=>!active.some(product=>product.id===id))} onClick={()=>void run('quick_products_set',{quick_product_ids:ids},'Productos frecuentes guardados')}>Guardar productos frecuentes</button>
 </section>;
}
function TelegramSettings(){
 const [status,setStatus]=useState<TelegramStatus|null>(null),[chatId,setChatId]=useState(''),[enabled,setEnabled]=useState(false),[loading,setLoading]=useState(true),[saving,setSaving]=useState(false),[error,setError]=useState(''),[saved,setSaved]=useState(false);
 const [linkCode,setLinkCode]=useState(''),[linkBusy,setLinkBusy]=useState(false),[linkMessage,setLinkMessage]=useState(''),[testBusy,setTestBusy]=useState(false);
 const tokenInput=useRef<HTMLInputElement>(null);
 const load=async()=>{
  setLoading(true);setError('');
  try{
   const result=await invoke<TelegramStatus>('action',{kind:'telegram_status',payload:{}});
   const safe={enabled:result.enabled===true,chat_id:typeof result.chat_id==='string'?result.chat_id:null,token_configured:result.token_configured===true};
   setStatus(safe);setChatId(safe.chat_id||'');setEnabled(safe.enabled);
  }catch{setError('No se pudo cargar la configuración de Telegram.');}
  finally{setLoading(false);}
 };
 useEffect(()=>{void load();},[]);
 const submit=async(event:React.FormEvent<HTMLFormElement>)=>{
  event.preventDefault();if(saving)return;
  const token=tokenInput.current?.value||'';
  if(tokenInput.current)tokenInput.current.value='';
  const recipient=chatId.trim();
  setSaved(false);setError('');
  if(!recipient&&status?.chat_id){setError('Introduce el chat ID configurado para conservarlo.');return;}
  if(enabled&&(!recipient||(!status?.token_configured&&!token))){setError('Introduce el token y el chat ID antes de activar Telegram.');return;}
  setSaving(true);
  try{
   const payload:Row={enabled};
   if(token)payload.token=token;
   if(recipient)payload.chat_id=recipient;
   const result=await invoke<TelegramStatus>('action',{kind:'telegram_settings_set',payload});
   const safe={enabled:result.enabled===true,chat_id:typeof result.chat_id==='string'?result.chat_id:null,token_configured:result.token_configured===true};
   setStatus(safe);setChatId(safe.chat_id||'');setEnabled(safe.enabled);setSaved(true);setLinkCode('');setLinkMessage('');
  }catch{setError('No se pudo guardar la configuración de Telegram. Revisa los datos e inténtalo de nuevo.');}
  finally{setSaving(false);}
 };
 const beginLink=async()=>{if(linkBusy)return;setLinkBusy(true);setError('');setLinkMessage('');try{const result=await invoke<{code:string;expires_in_seconds:number}>('action',{kind:'telegram_link_start',payload:{}});setLinkCode(result.code);}catch{setError('No se pudo generar el código. Revisa que el token esté guardado.');}finally{setLinkBusy(false);}};
 const checkLink=async()=>{if(linkBusy)return;setLinkBusy(true);setError('');setLinkMessage('');try{const result=await invoke<{linked:boolean;status?:TelegramStatus}>('action',{kind:'telegram_link_check',payload:{}});if(result.linked&&result.status){setStatus(result.status);setChatId(result.status.chat_id||'');setEnabled(result.status.enabled);setLinkCode('');setLinkMessage('Chat vinculado. Activa Telegram y guarda los ajustes si estaba desactivado.');}else setLinkMessage('Aún no aparece el código. Envíalo al bot y vuelve a comprobar.');}catch{setError('No se pudo comprobar el código. Si otro servicio usa getUpdates o un webhook, configura el chat ID manualmente.');}finally{setLinkBusy(false);}};
 const sendTest=async()=>{if(testBusy)return;setTestBusy(true);setError('');setLinkMessage('');try{await invoke('action',{kind:'telegram_test_send',payload:{}});setLinkMessage('Prueba enviada al chat configurado.');}catch{setError('No se pudo enviar la prueba. Comprueba la conexión y el destinatario.');}finally{setTestBusy(false);}};
 return <section className="panel telegram-settings" aria-label="Ajustes de Telegram"><h2>Telegram</h2><p>Guarda el token del bot en este equipo y vincula tu chat con un código temporal. También puedes indicar el chat ID manualmente.</p>
  {loading?<p role="status">Cargando configuración de Telegram…</p>:status?<>
   <div className="telegram-summary"><span className={status.enabled?'tag green':'tag'}>{status.enabled?'Configuración activada':'Configuración desactivada'}</span><span>Token: {status.token_configured?'Configurado':'Sin configurar'}</span><span>Destinatario: {status.chat_id||'Sin configurar'}</span></div>
   <form onSubmit={submit}><div className="form-grid two"><Field label="Token del bot" hint={status.token_configured?'Déjalo vacío para conservar el token actual.':'Se guarda solo en este equipo.'}><input ref={tokenInput} type="password" autoComplete="off" spellCheck={false} maxLength={1024}/></Field><Field label="Chat ID manual"><input value={chatId} onChange={event=>{setChatId(event.target.value);setSaved(false);}} maxLength={256} autoComplete="off" spellCheck={false}/></Field></div>
    <label className="telegram-toggle"><input type="checkbox" checked={enabled} onChange={event=>{setEnabled(event.target.checked);setSaved(false);}}/><span>Activar Telegram</span></label>
    <button type="submit" disabled={saving}>{saving?'Guardando…':'Guardar ajustes de Telegram'}</button>
   </form><div className="telegram-link"><h3>Vincular un chat</h3><p>Crea tu bot con @BotFather y guarda su token aquí. Abre tu bot en Telegram, pulsa Iniciar y envíale el código exacto que aparece aquí. Caduca a los 10 minutos. No compartas el token con nadie.</p><div className="actions"><button type="button" className="secondary" disabled={!status.token_configured||linkBusy} onClick={()=>void beginLink()}>{linkBusy?'Comprobando…':'Generar código'}</button>{linkCode&&<button type="button" className="secondary" disabled={linkBusy} onClick={()=>void checkLink()}>Comprobar código</button>}</div>{linkCode&&<p className="telegram-code" role="status">Código: <strong>{linkCode}</strong></p>}<small className="block muted">Si el bot ya usa getUpdates o un webhook, utiliza el chat ID manual.</small></div>
   {status.enabled&&status.chat_id&&<button type="button" className="secondary" disabled={testBusy} onClick={()=>void sendTest()}>{testBusy?'Enviando…':'Enviar prueba'}</button>}
   <small className="block muted">El token y el destinatario quedan en este equipo y no se incluyen en las copias .petbackup.</small>
   {saved&&<p className="notice success" role="status">Ajustes de Telegram guardados.</p>}
   {linkMessage&&<p className="notice success" role="status">{linkMessage}</p>}
  </>:<button type="button" className="secondary" onClick={()=>void load()}>Reintentar carga</button>}
  {error&&<p className="notice error" role="alert">{error}</p>}
 </section>;
}
function BackupModeSettings({data,refresh}:{data:Snapshot;refresh:()=>Promise<boolean>}){
 const current=data.backup_mode||'every_24_hours';
 const [mode,setMode]=useState<BackupMode>(current);
 const [saving,setSaving]=useState(false),[saved,setSaved]=useState(false),[error,setError]=useState('');
 useEffect(()=>setMode(current),[current]);
 const saveMode=async()=>{
  setSaving(true);setSaved(false);setError('');
  try{
   const result=await invoke<{mode:BackupMode}>('action',{kind:'backup_mode_set',payload:{mode}});
   if(result.mode!==mode)throw new Error('Modo no confirmado');
   if(await refresh())setSaved(true);
  }catch{setError('No se pudo guardar el modo de copia. Inténtalo de nuevo.');}
  finally{setSaving(false);}
 };
 const close=data.afternoon_backup;
 return <div className="backup-mode-settings"><Field label="Modo de copia automática"><select value={mode} onChange={event=>{setMode(event.target.value as BackupMode);setSaved(false);setError('');}}><option value="disabled">Desactivadas</option><option value="every_24_hours">Cada 24 horas</option><option value="after_evening_shift">Tras cerrar el turno tarde</option></select></Field><button type="button" className="secondary" disabled={saving||mode===current} onClick={()=>void saveMode()}>{saving?'Guardando…':'Guardar modo de copia'}</button>
  {saved&&<p className="notice success" role="status">Modo de copia guardado.</p>}
  {error&&<p className="notice error" role="alert">{error}</p>}
  {current==='disabled'&&<p className="muted">Las copias automáticas están desactivadas. Puedes crear una copia manual cuando quieras.</p>}
  {current==='every_24_hours'&&<p className="muted">Copia automática cada 24 horas mientras DoggyApp está abierta. Si estaba cerrada, se comprueba al abrirla.</p>}
  {current==='after_evening_shift'&&<><p className="muted">Tras confirmar el cierre del turno tarde, DoggyApp intenta crear una copia verificada. Si estaba cerrada o falla el destino, vuelve a intentarlo al abrirla o en la siguiente comprobación.</p>
   {!data.backup_destination&&<p className="notice warn" role="status">Elige una carpeta de destino para activar la copia tras el cierre de tarde.</p>}
   {close===undefined?<p className="muted">No se pudo consultar el estado del cierre de tarde.</p>:close===null?<p className="muted">Aún no hay un cierre de tarde confirmado.</p>:close.backed_up?<p className="notice success" role="status">Cierre de tarde del {close.business_date} confirmado. Copia completada y verificada.</p>:data.backup_error&&data.backup_destination?<p className="notice error" role="alert">Cierre de tarde del {close.business_date} confirmado. Hubo un error de copia y el cierre sigue pendiente de reintento.</p>:<p className="notice warn" role="status">Cierre de tarde del {close.business_date} confirmado. Copia pendiente.</p>}
  </>}
 </div>;
}
function Settings({data,run,refresh,last}:Props&{refresh:()=>Promise<boolean>;last:Row|null}){return <><div className="columns backup-panels"><section className="panel"><span className="tag green">COPIAS COMPLETAS</span><h2>Una copia para estar tranquilo</h2><p>Incluye productos, ventas, historial, adjuntos y configuración portable. El archivo se verifica antes de darlo por terminado.</p><div className="backup-status"><span>Última copia completada</span><b>{last?new Date(last.time*1000).toLocaleString('es-ES'):'Todavía no hay copias'}</b>{last&&<small className="path">{last.path}</small>}</div><BackupModeSettings data={data} refresh={refresh}/><Field label="Carpeta de destino"><div className="path path-box">{data.backup_destination||'Sin seleccionar'}</div></Field><div className="actions"><button className="secondary" onClick={async()=>{const p=await open({directory:true,multiple:false,title:'Destino de las copias'});if(typeof p==='string')await run('backup_destination',{path:p},'Destino de copias guardado');}}>Elegir carpeta</button><button disabled={!data.backup_destination} onClick={()=>run('backup',{},'Copia completada y verificada')}>Crear copia ahora</button></div><small className="block muted">Una carpeta sincronizada no confirma una subida a la nube.</small></section><section className="panel"><h2>Restaurar una copia</h2><p>Usa un archivo .petbackup para recuperar tu tienda o trasladarla a otro equipo.</p><div className="restore-note"><b>La restauración reemplaza los datos activos.</b><p>Primero se valida la copia y se guarda un respaldo de seguridad del estado actual. No combines operaciones realizadas en dos equipos.</p></div><button className="secondary" onClick={async()=>{const path=await open({multiple:false,filters:[{name:'Respaldo de DoggyApp',extensions:['petbackup']}]});if(typeof path==='string'&&await confirm('Se sustituirán TODOS los datos actuales por los del respaldo. Se conservará una copia de seguridad local del estado anterior. ¿Restaurar este archivo?',{title:'Confirmar sustitución de datos',kind:'warning'}))await run('restore',{path,confirmed:true},'Restauración completada. El estado anterior se conserva en la carpeta recovery.');}}>Seleccionar respaldo y restaurar</button><small className="block muted">Para cambiar de ordenador: termina las operaciones, crea la copia, cierra DoggyApp en el equipo anterior y restaura en el nuevo.</small></section></div>
 <QuickProductsSettings key={JSON.stringify(data.config.quick_product_ids||[])} data={data} run={run}/>
 <TelegramSettings/>
 <section className="panel"><h2>Tu tienda</h2><form key={JSON.stringify(data.config)} onSubmit={e=>{const v=formData(e);void run('config',{...v,quantity_decimals:3});}}><div className="form-grid two"><Field label="Nombre del negocio"><input name="shop_name" required defaultValue={data.config.shop_name}/></Field><Field label="Moneda de trabajo" hint="Importes con dos decimales. No hay conversión de moneda."><select name="currency" defaultValue={data.config.currency}><option value="">Selecciona una moneda…</option>{['EUR','USD','ARS','CLP','COP','MXN','PEN','UYU','BRL'].map(c=><option key={c}>{c}</option>)}</select></Field></div><button>Guardar configuración</button></form></section><section className="panel"><h2>Adjuntos de la tienda</h2><p>Conserva documentos de referencia de hasta 25 MB cada uno. Se incluyen en los respaldos y no se ejecutan dentro de la aplicación.</p><button className="secondary" onClick={async()=>{const path=await open({multiple:false});if(typeof path==='string')await run('attach',{path},'Adjunto guardado e incluido en futuras copias');}}>Añadir archivo</button><ul className="file-list">{data.attachments.map(a=><li key={a}>{a}</li>)}</ul><details><summary>Ubicación local de los datos</summary><p className="path">{data.data_path}</p><p>No muevas esta carpeta a una unidad de red ni a una carpeta sincronizada. Usa respaldos para trasladar los datos.</p></details></section></>}
const root=document.getElementById('root');
if(root)createRoot(root).render(<App/>);
