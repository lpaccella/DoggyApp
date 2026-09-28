# Avisos de Telegram

Telegram es opcional. DoggyApp registra envíos y cierra caja en SQLite aunque el equipo no tenga Internet o Telegram falle. Los avisos se preparan localmente y un proceso independiente intenta enviarlos después. El envío necesita que DoggyApp esté abierta, Telegram esté activado y el equipo tenga conexión.

## Configuración y destinatario

1. Un Admin crea su bot con @BotFather y guarda el token en **Copias y ajustes → Telegram**, directamente en su equipo. No tiene que entregar el token al desarrollador ni incluirlo en incidencias o capturas.
2. Para vincular un chat privado, abre el bot, pulsa **Iniciar**, genera un código en DoggyApp y envía al bot ese código exacto. Pulsa **Comprobar código** dentro de los 10 minutos. Solo el chat privado que envía el código vigente queda configurado como destinatario.
3. Activa Telegram y guarda los ajustes. **Enviar prueba** envía un mensaje al destinatario guardado cuando hay conexión. Si `getUpdates` está ocupado por otra integración o existe un webhook, Admin puede introducir el `chat_id` manualmente; debe comprobarlo con **Enviar prueba**.

El token y el `chat_id` se guardan en la configuración local del dispositivo (`control.sqlite`), fuera de `config.json` y de las copias `.petbackup`. La respuesta de configuración muestra si hay token y cuál es el destinatario, pero nunca devuelve el token. Solo Admin puede consultar o cambiar esta configuración. Desactivar Telegram conserva los ajustes locales y detiene el procesamiento; los avisos ya pendientes permanecen en la cola. Al volver a activar, esos pendientes se enviarán al destinatario **configurado en ese momento**, que puede ser distinto del que estaba configurado cuando se crearon.

## Contenido y privacidad

- Al crear un envío nuevo con Telegram activado se guarda un aviso con nombre y apellido del cliente, dirección, teléfono, fecha, franja, productos y total, indicando que entrega y cobro siguen pendientes. La referencia interna figura al final como dato secundario. Los datos del cliente se presentan en una sola línea por campo, sin modificar el registro comercial. Crear el envío descuenta stock, pero no crea venta ni cobro.
- Al cerrar correctamente **tarde** se guarda un resumen de la fecha comercial, con mañana, tarde y total: ventas netas, ganancia neta o «no disponible», y efectivo esperado, contado y diferencia de los turnos cerrados. Es una fotografía de los importes al cierre. Cerrar **mañana** no genera resumen. El efectivo esperado no se presenta como ventas.
- El contenido de los avisos queda en `notification_outbox` dentro de `data.sqlite` y, por tanto, en las copias comerciales. El aviso de envío contiene datos personales de contacto, productos e importes. Al enviarse, el mensaje sale del equipo hacia Telegram y al chat configurado. Usa un destinatario autorizado y datos de prueba para la aceptación manual. Los avisos ya creados conservan el texto guardado al crearse; este formato se aplica a envíos nuevos.

## Cola y reintentos

| Estado | Significado |
| --- | --- |
| `pending` | Guardado para enviar. También sigue así tras un fallo de red o de Telegram, con una nueva hora de intento. |
| `sent` | Telegram respondió que aceptó el mensaje. Se conserva el registro y no se reenvía en los ciclos siguientes. |
| `failed` | Estado terminal usado para avisos pendientes de una copia restaurada: se conserva su contenido, pero no se reenvía. |

El procesador revisa la cola al arrancar y cada 60 segundos, hasta cinco avisos por ciclo. Cada intento incrementa `attempts`. Si falla, espera 60 segundos para el primer reintento y duplica la espera sucesivamente hasta un máximo de una hora. Una reserva temporal en SQLite impide que dos procesadores activos reclamen simultáneamente el mismo aviso; la petición HTTPS ocurre fuera de la transacción y del mutex de `Runtime`. Con DoggyApp cerrada no hay intentos: los avisos y sus plazos quedan guardados hasta volver a abrirla. Si Telegram aceptó un mensaje pero la app se cerró antes de registrar `sent`, un reintento posterior podría repetirlo; la entrega externa exactamente una vez no está garantizada.

## Copia y restauración

`.petbackup` conserva la cola y los datos comerciales, pero no el token ni el `chat_id`. Al restaurar, DoggyApp migra y valida el esquema, conserva el contenido y los intentos de cada aviso, y cambia los pendientes históricos a `failed` para que no se reenvíen. Conserva un respaldo de seguridad de los datos que sustituye. En el mismo equipo permanecen los ajustes locales de Telegram; en otro equipo hay que configurarlos de nuevo. La restauración no convierte avisos históricos en nuevas operaciones comerciales.

La aceptación con un bot real y desconexión se describe en [`tests/manual/telegram.md`](../tests/manual/telegram.md). Las pruebas automáticas usan transporte simulado y no verifican entrega real.
