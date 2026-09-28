# Verificación manual de Envíos

## Registro de verificación — macOS, 2026-09-25

La revisión se preparó con una instancia Tauri de pruebas mediante `tauri dev --config /private/tmp/doggyapp-deliveries-manual-20260925.conf.json`. La configuración temporal cambia el identificador a `com.doggyapp.deliveries.qa20260925`; se comprobó que creó su propia carpeta en `~/Library/Application Support/com.doggyapp.deliveries.qa20260925`. No se abrió, limpió ni restauró la base comercial.

| Comprobación | Resultado | Evidencia o pendiente |
| --- | --- | --- |
| Rust: `source scripts/env.sh && CARGO_NET_OFFLINE=true npm test` | Pasó | 4 tests unitarios y 104 de integración. |
| UI: `source scripts/env.sh && npm run test:ui` | Pasó | 7 archivos, 72 tests; 28 son de Envíos con backend simulado. |
| Frontend: `source scripts/env.sh && npm run build` | Pasó | `tsc` y `vite build` terminaron sin errores. |
| Arranque Tauri aislado | Pasó parcialmente | Compiló y ejecutó `target/debug/doggyapp`; el proceso permaneció activo y creó la base aislada. No se pudo observar la ventana. |
| Crear y listar envíos en la ventana nativa | Pendiente | No ejecutado mediante la interfaz macOS. Seguir los casos detallados abajo con la base aislada. |
| Marcar entrega, cobrar y cancelar en la ventana nativa | Pendiente | No ejecutado mediante la interfaz macOS. |
| Consultar estadísticas y restaurar un backup desde la ventana nativa | Pendiente | No ejecutado mediante la interfaz macOS. Usar solo un backup de la base de pruebas. |

La herramienta de control disponible no expone aplicaciones nativas de macOS (`getApp` no está disponible y el inventario no contiene ventanas). Por ello, los tests y el arranque no validan los clics, diálogos ni resultados visuales de Tauri. No se observó un defecto reproducible del flujo de Envíos que justificara cambiar código.

## Registro de verificación — Windows x64, 2026-09-25

**Estado general: pendiente.** El entorno accesible es macOS (`uname -s` → `Darwin`); no hay un equipo Windows disponible para instalar ni ejecutar DoggyApp. La versión del proyecto es `0.1.0`, pero no se verificó la versión de ningún binario instalado en Windows. Versión y edición de Windows, arquitectura del equipo, estado previo de WebView2, versión instalada antes de actualizar, ruta del instalador y hash del paquete: **no registrados porque no hubo equipo de prueba**. La compilación cruzada descrita en `docs/DISTRIBUCION-WINDOWS.md` no constituye evidencia de funcionamiento nativo.

| Caso en un equipo Windows con usuario y datos de prueba | Resultado | Paso y evidencia pendiente |
| --- | --- | --- |
| Instalación limpia y primera apertura | Pendiente | Registrar versión de Windows, arquitectura, versión de DoggyApp, nombre y SHA-256 del instalador, presencia previa de WebView2, pasos, captura o error exacto. |
| Actualización sobre una instalación anterior | Pendiente | Anotar versión anterior y nueva; verificar que se conservan cuentas, productos y envíos sintéticos. No usar datos comerciales. |
| Crear envío y descontar stock | Pendiente | Crear producto de prueba, anotar stock inicial, crear envío sin caja abierta y comprobar una sola reducción y ausencia de ingreso. |
| Listar y consultar detalle | Pendiente | Comprobar contacto, líneas, filtros y estados como Admin y Empleado; verificar que Empleado no recibe costes. |
| Marcar entrega | Pendiente | Registrar estado, fecha y responsable tras confirmar; comprobar que no cambia cobro ni stock. |
| Confirmar cobro | Pendiente | Verificar error con caja cerrada, método fijado al crear, una sola venta al abrir caja y ningún descuento adicional de stock. |
| Cancelar envío | Pendiente | Exigir motivo; comprobar reposición exacta una sola vez y rechazo de envíos cobrados o entregados. |
| Historial de ventas | Pendiente | Identificar la venta vinculada al envío cobrado y comprobar que pendiente y cancelado no figuran como ventas. |
| Estadísticas | Pendiente | Comparar periodos antes y después del cobro y comprobar que pendiente y cancelado no generan ingresos. |
| Backup y restauración | Pendiente | Crear `.petbackup` solo con datos sintéticos, restaurar en una instalación de prueba y verificar contactos, líneas, estados, vínculo de venta y auditoría. Registrar también el resultado de Mac → Windows y Windows → Mac si se ensaya. |

**Comandos Windows previstos, no ejecutados:** en PowerShell, desde la raíz del proyecto, `npm ci`, `cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --locked` y `npm run tauri build -- --target x86_64-pc-windows-msvc --bundles nsis --ci`, según `docs/DISTRIBUCION-WINDOWS.md`. Para probar la instalación o actualización, ejecutar el instalador resultante en el equipo Windows y registrar cada acción de la tabla. No hay fallos nativos reproducidos ni logs que adjuntar.

## Comprobación manual: venta con envío (macOS)

**Estado:** pendiente de revisión en la aplicación Tauri con una base de pruebas.

1. Inicia sesión como Admin y abre **Ventas**. Cambia entre **Venta normal** y **Venta con envío**. Comprueba que el flujo normal conserva su botón y exige caja abierta.
2. Sin abrir caja, selecciona **Venta con envío**, añade un producto y cambia cantidad y forma de pago. Comprueba que el total previsto cambia antes de guardar y que los campos de nombre, apellido, dirección, teléfono, fecha y franja están vacíos y son obligatorios.
3. Completa los campos y guarda una vez. Comprueba la confirmación de **Pago pendiente**, que las existencias bajan y que no aparece una venta ni un ingreso de caja. Repite con Empleado.
4. Intenta guardar con un campo vacío y una cantidad superior al stock. Comprueba que se muestra el error, se conservan los datos introducidos y no se duplica el envío. Comprueba también que un producto agotado no se puede añadir al carrito.
5. Con Admin, elige un precio especial disponible en un pago no efectivo; comprueba el total y el precio guardado. Con Empleado, comprueba que esa modalidad no se ofrece.

## Comprobación manual: listado de Envíos

**Estado:** pendiente de revisión en la aplicación Tauri con cuentas Admin y Empleado y una base de pruebas que contenga varios envíos.

1. Inicia sesión como Admin y abre **Envíos**. Comprueba que aparecen fecha y franja, cliente, total, estado de entrega y estado de cobro. Abre **Ver detalle** y comprueba teléfono, dirección, forma de pago, artículos, cantidades, precios y total. En un envío pendiente de entrega y cobro deben aparecer **Marcar realizado**, **Confirmar cobro** y **Cancelar envío**.
2. Repite con Empleado. Comprueba que puede abrir la misma sección y el detalle, y que no se muestran costes, aunque existan en los datos guardados.
3. Filtra por estados de entrega y cobro y por fechas de entrega. Comprueba que **Quitar filtros** restaura el listado y que cambiar cualquier filtro vuelve a la primera página.
4. Con más de 20 resultados, avanza y retrocede páginas; verifica que el detalle corresponde a la página visible. Aplica filtros sin coincidencias y comprueba el mensaje de vacío.
5. Si `delivery_list` falla, comprueba el aviso de error y **Reintentar**. Comprueba también el indicador **Cargando envíos…** mientras tarda la consulta.

## Comprobación manual: marcar entrega realizada

**Estado:** pendiente de revisión en Tauri con cuentas Admin y Empleado y envíos de prueba pendientes, cobrados y cancelados.

1. Como Admin, abre el detalle de un envío pendiente de cobro y pulsa **Marcar realizado**. Cancela el diálogo y comprueba que continúa pendiente. Vuelve a pulsar, confirma y comprueba **Entregado** en lista y detalle, el mensaje de éxito y **Cobro: Pendiente**. La acción debe desaparecer.
2. Repite como Empleado con un envío ya cobrado y entrega pendiente. Tras confirmar, comprueba **Entregado** y **Cobro: Cobrado**. El responsable y la fecha de entrega deben constar al volver a consultar el envío.
3. Comprueba que la acción no aparece en envíos entregados o cancelados. Si el comando falla, debe aparecer el error y quedar disponible el reintento, sin dobles registros al pulsar de nuevo.
4. Comprueba en la base de pruebas que marcar la entrega no añade ventas, movimientos de caja ni de stock.

## Comprobación manual: confirmar cobro

**Estado:** pendiente de revisión en Tauri con cuentas Admin y Empleado y envíos de prueba pendientes, cobrados y cancelados.

1. Como Admin, abre un envío pendiente de cobro. Verifica su total y forma de pago en el detalle. Pulsa **Confirmar cobro** y comprueba que el diálogo muestra ambos sin permitir editarlos. Cancela y verifica que continúa pendiente.
2. Con la caja cerrada, confirma el diálogo. Comprueba el error de caja cerrada, el estado **Pendiente** y que el botón permite reintentar. Abre la caja y reintenta; comprueba **Cobrado** en lista y detalle, el aviso de éxito y que desaparece el botón.
3. Repite como Empleado con un envío entregado y pendiente de cobro. Verifica que puede cobrarlo y que su estado de entrega no cambia.
4. Comprueba que no aparece **Confirmar cobro** en envíos ya cobrados o cancelados. Durante una respuesta lenta, comprueba que los botones quedan deshabilitados y dos clics no crean dos cobros.
5. En la base de pruebas, verifica que el cobro creó una sola venta con la forma de pago elegida al crear el envío y que no volvió a descontar stock. Para efectivo, verifica el movimiento de caja correspondiente.

## Comprobación manual: cancelar envío

**Estado:** pendiente de revisión en Tauri con cuentas Admin y Empleado y envíos de prueba.

1. Como Admin y Empleado, abre un envío pendiente de entrega y cobro. Comprueba que aparece **Cancelar envío**. En envíos cobrados, entregados o cancelados, comprueba que no aparece.
2. Abre la cancelación e intenta continuar con motivo vacío o espacios. Comprueba el aviso y que no se envía ninguna cancelación. Escribe un motivo y cancela el diálogo de confirmación; el envío debe seguir pendiente y el motivo permanecer escrito.
3. Confirma la cancelación. Comprueba **Cancelado** y el motivo en lista y detalle, que desaparecen las acciones y que las existencias del catálogo aumentan exactamente en las cantidades de las líneas. Vuelve a consultar el envío tras navegar por la aplicación.
4. Provoca un error de backend en una base de pruebas. Comprueba que se mantiene **Pendiente**, el motivo y el stock anterior; vuelve a intentar y comprueba que no hay doble reposición. Durante una respuesta lenta, comprueba que no se pueden enviar dos cancelaciones.
5. Comprueba en la base de pruebas los movimientos de reversión y la fecha y usuario de la sesión. El historial del envío y sus líneas debe permanecer; no debe aparecer una venta, devolución ni movimiento de caja por la cancelación.

## Comprobación manual: estadísticas y restauración

**Estado:** pendiente de ejecución en la ventana Tauri con la base aislada indicada arriba.

1. En la base de pruebas, anota las cifras de Estadísticas antes de cobrar un envío pendiente. Comprueba que crearlo o cancelarlo no añade ingresos.
2. Cobra un envío de prueba con la caja abierta. Comprueba que su venta aparece en Historial y su importe en el periodo de caja correspondiente de Estadísticas, sin un segundo descuento de stock.
3. Crea al menos un envío pendiente, uno entregado, uno cobrado y uno cancelado, todos con contactos sintéticos. Como Admin, guarda un backup en una carpeta de pruebas y anota los IDs y estados visibles.
4. Restaura ese backup desde la aplicación de pruebas. Comprueba que la sesión se cierra; inicia sesión de nuevo y verifica contactos, líneas, estados, responsables, motivo de cancelación y vínculo de venta en Historial. Repite la consulta como Empleado y comprueba que no aparecen costes.
