# Prueba manual de impresión

## Plantilla de prueba previa (retirada)

Antes de los reportes de estadísticas, la sección **Estadísticas** de Admin contenía una plantilla de prueba, sin datos de ventas: nombre de la tienda, título, fecha y hora de generación, filtros «Desde» y «Hasta», y una segunda hoja para comprobar el salto de página. Los pasos y resultados siguientes conservan el historial de esa comprobación; la plantilla ya no aparece en la app.

## Comprobación en macOS

1. Ejecutar `source scripts/env.sh && npm run build` y `source scripts/env.sh && npm run tauri dev`.
2. Entrar como Admin, abrir **Estadísticas** y localizar el panel compacto **Prueba de impresión**. Comprobar que muestra los filtros de fecha, el botón y la indicación de dos páginas. El contenido completo de la plantilla se muestra en la vista previa del sistema.
3. Seleccionar dos fechas distintas y pulsar **Imprimir / Guardar como PDF**. Verificar que se abre la vista previa de impresión del sistema. Si no aparece, anotar la versión de macOS, la acción realizada y cualquier error; detener la prueba sin asumir que se ha generado un PDF.
4. En la vista previa, comprobar que solo aparece la plantilla, sin navegación, controles ni estadísticas. Debe haber dos páginas: la primera con encabezado y filtros; la segunda debe empezar por «Continuación de prueba». Comprobar que no hay páginas en blanco ni texto cortado.
5. Usar la opción del sistema para guardar como PDF. Abrir el archivo y comprobar legibilidad, fechas, nombre de tienda y orden de páginas. Repetir con filtros vacíos para comprobar «Sin fecha inicial» y «Sin fecha final».

## Resultado observado el 26-09-2026

- `source scripts/env.sh && npm run build`: **correcto** (`tsc` y `vite build`).
- `source scripts/env.sh && npm run test:ui`: **correcto** (11 archivos, 87 pruebas). Estas pruebas no ejercitan el diálogo nativo de impresión.
- `source scripts/env.sh && npm run tauri dev`: dentro del sandbox, Vite falló con `listen EPERM ... 127.0.0.1:1420`; fuera del sandbox, Vite arrancó en `127.0.0.1:1420` y Cargo lanzó `target/debug/doggyapp`. Se detuvo la sesión después de la comprobación.
- **Bloqueo de comprobación visual:** la sesión de herramientas no tuvo acceso a una pantalla o ventana de la app. `screencapture` devolvió `could not create image from display` incluso fuera del sandbox; el inventario de interfaz no mostró aplicaciones y reportó un error al iniciar su servidor. No se pudo pulsar el botón, observar la vista previa ni generar y abrir un PDF.
- **Pendiente:** completar los pasos 2–5 en una sesión macOS con pantalla y cuenta Admin. No hay resultado nativo de Windows.

## Catálogo de productos activos

1. En una sesión Admin, abrir **Productos** y localizar el panel compacto **Imprimir catálogo activo** al comienzo de la sección. Debe mostrar filtros, botón y número de productos, sin extender la página con la tabla imprimible. Entrar como Empleado y verificar que esta sección de impresión no está disponible.
2. Filtrar por búsqueda y categoría. Comprobar que el contador cambia con ambos filtros. Abrir la vista previa nativa y verificar que la tabla solo contiene productos activos y muestra nombre, código, barras, categoría y precios de venta, efectivo y especial. El resumen debe indicar «Estado: activos», búsqueda y categoría; no debe aparecer el coste. Probar un código de barras con ceros iniciales y una búsqueda sin resultados.
3. Con un catálogo de pruebas que ya contenga nombres y categorías largos, pulsar **Imprimir / Guardar como PDF**. Revisar que el texto se ajusta dentro de su celda sin invadir las columnas vecinas, que el precio y el código siguen legibles y que no se corta ninguna fila.
4. Con un catálogo de pruebas ya preparado que ocupe varias páginas, revisar los saltos: cada página debe conservar el encabezado de columnas, ninguna fila debe quedar partida y no deben aparecer páginas vacías.
5. Guardar como PDF y abrirlo. Comparar el número de filas, nombres, códigos, barras, categoría y precios con los filtros elegidos y la vista previa nativa. Comprobar fecha de generación y filtros, así como ausencia de formularios, botones, enlaces de edición, costes y productos inactivos. Repetir con los filtros vacíos.

### Resultado observado el 26-09-2026

- `source scripts/env.sh && npm run build`: **correcto**. `source scripts/env.sh && npm run test:ui`: **correcto**, 12 archivos y 88 pruebas; la nueva prueba comprueba filtrado de activos, precios y ausencia de costes y botones dentro del reporte, además de la llamada al diálogo.
- `source scripts/env.sh && npm run tauri dev`: Vite arrancó en `127.0.0.1:1420` y Cargo lanzó `target/debug/doggyapp` fuera del sandbox. Se detuvo la sesión al finalizar el intento.
- **Revisión del PDF bloqueada:** el control de interfaz no expone aplicaciones nativas en este entorno (`cua.getApp is not a function`; el inventario está vacío y falla el servidor de interfaz). No se pudo abrir la vista previa, guardar un PDF ni verificar visualmente nombres largos o encabezados entre páginas. Los pasos 1–5 quedan pendientes en un macOS con pantalla. No hay validación nativa en Windows.

### Prueba observada por el usuario

- En la app nativa abierta, al pulsar **Imprimir / Guardar como PDF** en el catálogo **no ocurrió nada**: no apareció diálogo ni vista previa. Es un fallo del mecanismo inicial basado en `window.print()` en este entorno; no se generó un PDF. Este resultado se registró antes de cambiar el mecanismo de impresión.
- Corrección posterior: el botón invoca `print_report`, que comprueba la sesión Admin en Rust y llama a `WebviewWindow::print()` en macOS. Si la llamada devuelve error, la UI lo muestra. Tras reiniciar la app y volver a entrar como Admin, el usuario confirmó que **sí se abre el diálogo de impresión**. El PDF y sus saltos de página aún requieren revisión.
- Verificación de la corrección: `npm run build` correcto; `CARGO_NET_OFFLINE=true npm test` pasó 23 pruebas unitarias y 128 de integración; `npm run test:ui` pasó 89 pruebas. Ninguna de estas pruebas automáticas sustituye la revisión del PDF guardado.

### Ajuste visual del 27-09-2026

- El reporte completo se oculta en la pantalla de la app y se habilita mediante `@media print`. En **Productos**, el panel de impresión queda al comienzo de la sección con filtros, contador y botón; hay que confirmar que la tabla aparece en la vista previa nativa.
- `source scripts/env.sh && npm run build`: correcto. `source scripts/env.sh && npm run test:ui`: 89 pruebas correctas. Tras añadir una comprobación del contador compacto, las 2 pruebas de `catalog-print.test.tsx` también pasaron.
- `source scripts/env.sh && npm run tauri dev`: Vite arrancó en `127.0.0.1:1420` y Cargo lanzó `target/debug/doggyapp`. La herramienta de interfaz sigue sin exponer aplicaciones nativas, por lo que falta confirmar visualmente en la ventana y revisar un PDF guardado tras este ajuste.

## Existencias actuales

1. Entrar como Admin, abrir **Inventario** y localizar el panel compacto **Imprimir inventario**. Elegir «Existencias actuales». Comprobar que el contador coincide con los productos del estado cargado y que el panel no muestra costes ni alarga la página con la tabla. Entrar como Empleado y verificar que no existe esta opción.
2. Pulsar **Imprimir / Guardar como PDF**. En la vista previa, comprobar nombre de tienda, título **Existencias actuales**, fecha y hora de generación, encabezados repetidos «Producto», «Código», «Cantidad» y «Unidad». Esta vista es una fotografía del estado consultado; no es el historial de movimientos.
3. Comparar cada cantidad con las existencias que muestra la app para ese producto en el mismo estado cargado. Incluir productos en **unidad** (enteros), en **kg** (hasta tres decimales), con stock **cero** y, si existen, productos **inactivos** con stock. Comprobar que no aparecen costes.
4. Usar un catálogo de pruebas ya preparado con nombres largos y suficientes filas para varias páginas. Confirmar que los nombres y códigos se ajustan dentro de sus columnas, que cada página conserva los encabezados, que ninguna fila queda partida y que no hay páginas vacías.
5. Guardar como PDF y abrirlo. Revisar que cantidad, unidad, código, fecha y hora son legibles y coinciden con la vista previa. Anotar la ruta del PDF y el resultado de la comparación; no modificar stock para esta comprobación.

### Resultado observado el 27-09-2026

- `source scripts/env.sh && npm run build`: correcto. `source scripts/env.sh && npm run test:ui`: 13 archivos y 90 pruebas correctas; el caso de existencias comprueba unidades, kg, cero, inactivos, ausencia de costes y la llamada a impresión.
- `npm run tauri dev` ya mantenía abiertos Vite y `target/debug/doggyapp` durante esta comprobación; el servidor local respondió `HTTP/1.1 200 OK` tras el cambio.
- **PDF pendiente de revisión:** el inventario de interfaz no expone la ventana nativa de macOS (`apps: []`), así que no se pudo pulsar el botón, guardar el PDF ni confirmar visualmente saltos de página y cantidades. Los pasos 2–5 siguen pendientes de un PDF generado desde la app. No hay resultado nativo de Windows.

## Movimientos de inventario por fechas

1. En una base de **pruebas** con al menos 501 movimientos dentro de un mismo rango, entrar como Admin, abrir **Inventario**, elegir «Movimientos por fechas» y fijar «Desde» y «Hasta». El historial habitual sigue mostrando solo los últimos 500; no usarlo para contar el reporte.
2. Pulsar **Imprimir / Guardar como PDF**. Comprobar que la vista previa indica el rango inclusivo y el total consultado, y que la tabla contiene exactamente ese número de filas de datos. Revisar fecha UTC, producto y código, tipo, cantidad con unidad y motivo. Incluir movimientos en ambos días límite y comprobar que aparecen.
3. Guardar el PDF y abrirlo. En varias páginas, verificar que se repiten los encabezados de columnas, que ninguna fila se divide ni invade otra columna y que no hay páginas en blanco. Comparar el número de filas de datos del PDF con el total mostrado; registrar la ruta y el resultado de esa comparación.
4. Elegir un rango con más de 2.000 movimientos. Debe mostrarse el total y el mensaje «Reduce el rango de fechas» **antes** de abrir el diálogo de impresión. Reducir el rango y repetir. Comprobar también que Empleado no dispone de este reporte.

### Revisión del 27-09-2026

- Con datos sintéticos y el CSS real de `src/style.css`, Chrome Headless generó un PDF A4 de **32 páginas** con 501 movimientos. La extracción confirmó 501 identificadores únicos, encabezado de columnas en cada página y ninguna página vacía. La inspección visual de las páginas 1, 16 y 32 mostró el rango, el total y las columnas legibles, sin filas partidas ni fondo coloreado bajo la última fila.
- La prueba de UI comprueba que la tabla preparada contiene 501 filas, que muestra el rango consultado y que un error de exceso impide invocar la impresión.
- **Pendiente en la app nativa:** `npm run tauri dev` no pudo iniciar una segunda sesión porque Vite ya ocupaba `127.0.0.1:1420` (el servidor existente respondió HTTP 200). La herramienta de interfaz no expuso ninguna ventana nativa (`apps: []`). No se pudo guardar un PDF mediante el diálogo de DoggyApp ni compararlo con una base nativa de más de 500 movimientos. Repetir los pasos 1–4 en esa sesión antes de dar por validada la impresión nativa.

## Ventas por fechas · registro interno

1. En una base de **pruebas** con más de 200 ventas en un rango permitido, entrar como Admin, abrir **Ventas** y elegir «Desde» y «Hasta». Pulsar **Imprimir / Guardar como PDF**. El historial de pantalla solo pagina 50 y el `snapshot` tiene como máximo 200 ventas; ninguno determina el contenido del reporte.
2. En la vista previa, comprobar título «Ventas · registro interno», rango inclusivo, fecha de registro UTC y total de ventas incluidas. Contar las filas de datos y compararlas con ese total. Verificar las ventas de ambos días límite y las columnas de fecha, referencia interna completa, pago, total y estado de devolución. Incluir una venta sin devolución, otra con devolución parcial o total y otra cuya devolución se revirtió.
3. Guardar como PDF y abrirlo. En las **varias páginas**, comprobar que se repiten los encabezados, que las referencias largas se ajustan a su columna, que no se parte ninguna fila y que no hay páginas vacías. Comparar el número de referencias únicas del PDF con el total consultado. Confirmar que no hay datos de factura fiscal ni controles de la app. Anotar ruta del PDF y resultado.
4. Elegir un **rango vacío** y repetir. Debe mostrar el rango, «0 ventas incluidas» y «No hay ventas en este rango», sin tabla de datos.
5. Elegir un rango que supere 2.000 ventas o 10.000 registros combinados. Debe aparecer «Reduce el rango de fechas» antes de abrir la impresión; reducir el rango y repetir. Comprobar que Empleado no ve el panel y que Rust rechaza la consulta aunque se invoque directamente.

### Revisión del 27-09-2026

- `source scripts/env.sh && npm run build`: correcto. `source scripts/env.sh && npm run test:ui`: **93 pruebas correctas**. La prueba del reporte pasó con 205 ventas, rango vacío y rechazo por exceso; comprobó 205 filas de datos y que el diálogo solo se solicita después de recibir una respuesta completa.
- Con datos **sintéticos** y el CSS real de `src/style.css`, Chrome Headless generó un PDF A4 de **12 páginas**. La extracción encontró **205 filas y 205 referencias únicas**, encabezado en cada página y ninguna página vacía. La inspección visual de las páginas 1, 6 y 12 mostró columnas legibles y filas completas.
- `source scripts/env.sh && npm run tauri dev` se intentó: dentro del sandbox, Vite recibió `listen EPERM`; fuera del sandbox, el puerto `127.0.0.1:1420` ya estaba ocupado por una sesión Tauri previa. Se confirmó que el servidor existente respondió HTTP 200 y que `target/debug/doggyapp` seguía en ejecución. La herramienta de interfaz mostró `apps: []`, de modo que **no se guardó un PDF desde el diálogo nativo de DoggyApp**. Quedan pendientes los pasos 1–5 en esa ventana con una base de pruebas real; el PDF sintético valida la maquetación, no la ruta nativa de impresión.

## Estadísticas de venta y productos por periodo

1. Entrar como Admin en **Estadísticas** y probar cada tab: **Diaria por turno**, **Semanal**, **Mensual**, **Semestral** y **Anual**. En cada uno, fijar «Desde (inicio del periodo)» y «Hasta (inicio del periodo)», imprimir y guardar el PDF. Comparar filas, ventas netas y ganancias con la tabla visible. El filtro selecciona periodos por su fecha de inicio; no reparte los importes de un periodo que cruza el límite.
2. En cada PDF comprobar nombre de tienda, vista seleccionada, rango aplicado con la regla anterior, momento de generación, encabezados y orden de filas. En la vista diaria comprobar además el turno; en las otras, que el fin del periodo figure como **excluido**. No debe aparecer el otro reporte ni los controles de la app.
3. Elegir un rango sin periodos para cada vista y confirmar que el PDF indica **0 periodos incluidos** y «No hay ventas ni devoluciones para este periodo», sin tabla. Repetir con un periodo que tenga `net_profit_cents = null`: el PDF debe decir **Desconocida** y mostrar el número de líneas sin coste histórico; nunca `0,00` como sustituto.
4. En **Productos por periodo**, elegir «Desde» y «Hasta», esperar a que termine la consulta y probar **Más vendidos** y **Activos sin ventas en el periodo**. Guardar un PDF por tab. Comparar la vista, el rango inclusivo, cantidades vendidas y devueltas vigentes, códigos, unidades, estado inactivo y número de productos con lo visible. Confirmar que las devoluciones usan su fecha de registro y las ventas su fecha comercial.
5. Elegir un periodo vacío para los dos tabs de productos. Cada PDF debe mostrar el título de su tab, el rango y su mensaje de ausencia, sin tabla. Cambiar las fechas mientras la consulta carga: el botón debe quedar inactivo hasta recibir la respuesta del rango visible.
6. Con suficientes filas para varias páginas, comprobar encabezados repetidos, filas completas, texto dentro de columnas y ausencia de páginas vacías. Entrar como Empleado y confirmar que no dispone de **Estadísticas**; una invocación directa debe seguir rechazada por Rust.

### Revisión del 27-09-2026

- `source scripts/env.sh && npm run build`: correcto. `source scripts/env.sh && npm run test:ui`: **95 pruebas correctas**. Las nuevas pruebas comprueban las cinco vistas, el filtro por inicio de periodo, el rango vacío, la ganancia «Desconocida» con sus líneas sin coste y los dos tabs de producto. La impresión de producto solo se habilita cuando la respuesta de Rust coincide con el rango visible.
- Con datos **sintéticos** y el CSS real de `src/style.css`, Chrome Headless produjo **8 PDFs A4 de una página**: diaria, semanal, mensual, semestral, anual, periodo vacío, productos vendidos y productos sin ventas. La extracción confirmó vista, rango y generación, y que no aparece el otro reporte. Se inspeccionaron visualmente las ocho páginas: tablas legibles, sin solapamientos; la diaria muestra «Desconocida» y dos líneas sin coste histórico. Estas muestras validan maquetación y selección de reporte, no datos de una tienda real.
- `source scripts/env.sh && npm run tauri dev` se intentó: dentro del sandbox recibió `listen EPERM`; fuera del sandbox, el puerto 1420 ya estaba ocupado por una sesión Tauri previa. El servidor existente respondió HTTP 200 y `target/debug/doggyapp` seguía en ejecución. La herramienta de interfaz mostró `apps: []`, así que **no se pudo pulsar el botón ni guardar PDFs desde el diálogo nativo**. Quedan pendientes los pasos 1–6 en esa ventana, incluido el caso de varias páginas con datos reales.
