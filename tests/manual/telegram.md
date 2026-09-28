# Aceptación manual: Telegram sin conexión y recuperación

**Estado: pendiente de ejecución con el bot del usuario.** Las pruebas Rust y UI usan respuestas simuladas; no demuestran recepción en Telegram. Ejecutar esta secuencia en una instalación Tauri aislada, con catálogo y contactos sintéticos. No usar la base comercial ni guardar token, `chat_id`, código de vinculación o capturas que los muestren en el repositorio o en el informe.

## Preparación

1. Como Admin, crea el bot con @BotFather si aún no existe. En **Copias y ajustes → Telegram**, guarda el token directamente en DoggyApp con Telegram desactivado. Abre el chat del bot, pulsa **Iniciar**, genera el código temporal, envíaselo y pulsa **Comprobar código**. Si `getUpdates` no está disponible, configura el `chat_id` manualmente. Activa Telegram y guarda.
2. Con Internet, pulsa **Enviar prueba** y comprueba que aparece **una** prueba en el chat elegido. No registres el token ni el identificador real del chat en la evidencia.
3. En la instancia de pruebas, crea un producto sintético con stock `2`, precio de venta `10,00` y coste conocido. Anota su stock inicial. Elige una fecha comercial de pruebas sin turnos ni envíos previos. Usa solo datos de contacto ficticios aceptados por el formulario.

## Desconexión y operaciones locales

4. Desconecta el equipo de Internet (Wi‑Fi, Ethernet y VPN según corresponda) y comprueba la desconexión fuera de DoggyApp. Mantén la app abierta.
5. En **Ventas → Venta con envío**, registra una unidad del producto para la fecha de pruebas, franja **tarde** y una forma de pago no efectiva. Anota solo la referencia del envío. Debe aparecer como pendiente de entrega y cobro; el stock baja de `2` a `1` y no aparece una venta ni un cobro. La operación debe terminar normalmente sin esperar a Telegram.
6. Abre la caja de **tarde** para esa misma fecha con `20,00`, sin registrar ventas. Ciérrala con `19,00`. Debe devolver efectivo esperado `20,00`, contado `19,00` y diferencia `-1,00`; las ventas netas del día siguen en `0,00`. El cierre debe terminar normalmente sin esperar a Telegram. No debe aparecer todavía ninguno de los dos avisos en el chat mientras el equipo sigue sin Internet.

## Recuperación y comprobación

7. Reconecta Internet y deja DoggyApp abierta. Espera a que venza el plazo de reintento y pase el siguiente ciclo del procesador. Este revisa cada 60 segundos y, tras fallos repetidos, el plazo puede crecer hasta una hora; cerrar y abrir la app no adelanta un plazo pendiente.
8. Comprueba en el chat **un aviso del envío** que muestre nombre y apellido, dirección y teléfono ficticios, fecha, franja, producto y `10,00`, indicando entrega y cobro pendientes. La referencia anotada debe figurar al final, como dato secundario. No uses datos reales de clientes en esta prueba.
9. Comprueba en el mismo chat **un resumen de la fecha comercial**: mañana sin turno, tarde cerrada, ventas netas `0,00`, efectivo esperado `20,00`, contado `19,00` y diferencia `-1,00`. Debe haber un aviso de cada tipo, sin duplicados. Vuelve a consultar DoggyApp: el envío sigue pendiente de cobro, el stock es `1`, no se creó venta y el cierre conserva sus importes.

## Registro de resultado

| Comprobación | Resultado | Hora aproximada o incidencia, sin secretos |
| --- | --- | --- |
| Prueba recibida antes de desconectar | Pendiente | |
| Envío guardado sin Internet y sin venta/cobro | Pendiente | |
| Tarde cerrada sin Internet con importes exactos | Pendiente | |
| Aviso del envío recibido tras reconectar | Pendiente | |
| Resumen del día recibido tras reconectar | Pendiente | |
| Un solo aviso de cada tipo y datos comerciales intactos | Pendiente | |

Si algún paso falla, anota la operación, la hora y el mensaje de error **sin pegar el token ni una URL que lo contenga**. No marques la recepción real como verificada hasta observar ambos mensajes en el chat del usuario.
