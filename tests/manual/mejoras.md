# Casos manuales: mínimo de stock y aviso de reposición

## Inventario y modos de copia: comprobación nativa conjunta

**Estado:** pendiente de ejecución en una ventana Tauri real. Usar únicamente un perfil aislado y datos sintéticos; no abrir ni modificar el perfil comercial. Desde la raíz del repo, en una terminal:

```sh
qa_directory="$(mktemp -d /private/tmp/doggyapp-mejoras-XXXXXX)"
qa_config="$qa_directory/qa.conf.json"
qa_id="com.doggyapp.mejoras.qa$(date +%Y%m%d%H%M%S)"
qa_destination="$(mktemp -d /private/tmp/doggyapp-copias-XXXXXX)"
printf '{"identifier":"%s"}\n' "$qa_id" > "$qa_config"
printf 'Configuración: %s\nDestino: %s\n' "$qa_config" "$qa_destination"
source scripts/env.sh
npm run tauri dev -- --config "$qa_config"
```

Antes de introducir datos, confirma en **Copias y ajustes → Ubicación local de los datos** que la ruta pertenece al identificador `qa_id` impreso. Si no coincide, cierra esa instancia y detén la prueba. Para reiniciar, cierra la ventana y ejecuta el mismo comando `npm run tauri dev -- --config "$qa_config"` en la misma terminal, conservando el mismo perfil de prueba.

1. Crea una cuenta Admin y configura una moneda. En **Proveedores**, crea dos proveedores sintéticos A y B. En **Productos**, crea un producto asignado a A, otro a B y otro **Sin proveedor**. En **Inventario → Registrar movimiento**, comprueba que «Todos los proveedores» ofrece los tres, A solo el suyo y «Sin proveedor» solo el tercero. Selecciona el producto de A y cambia al filtro B: **Producto** debe quedar vacío y **Guardar movimiento** no debe registrar nada. Elige el producto de B, introduce cantidad `1` y motivo `Prueba filtro`, guarda y comprueba en existencias e historial que solo cambió ese producto una vez.
2. Antes de elegir destino, selecciona «Tras cerrar el turno tarde» en **Copias y ajustes** y comprueba el aviso para elegir carpeta. Vuelve a «Cada 24 horas», elige `qa_destination` y espera hasta dos comprobaciones del trabajador (aproximadamente dos minutos): debe aparecer un `.petbackup` y **Última copia completada** debe mostrarlo. Espera otra comprobación: no debe aparecer otra copia antes de 24 horas.
3. Cambia a «Desactivadas» y espera más de un minuto: no debe aparecer un archivo nuevo. Pulsa **Crear copia ahora**: debe crear una copia manual verificada, incluso con el modo desactivado. Anota los archivos existentes para distinguirlos de los siguientes.
4. Cambia a «Tras cerrar el turno tarde». En **Caja**, abre y cierra el turno **mañana** de una fecha de prueba: no debe aparecer una copia nueva después de dos minutos. Abre y confirma el cierre **tarde** de esa fecha: el cierre debe figurar en el historial; la pantalla puede mostrar «Copia pendiente» antes de que el trabajador termine. Tras el ciclo, debe mostrar **Copia completada y verificada** y exactamente un archivo nuevo. Espera otro ciclo y confirma que no se duplica.
5. Para probar un fallo, usa el turno **tarde** de otra fecha de prueba. Antes de cerrarlo, renombra desde Finder la carpeta `qa_destination` a un nombre `.offline`, sin borrar los archivos. Confirma el cierre y espera hasta dos ciclos: el cierre debe persistir, aparecer el error de copia y seguir pendiente de reintento. Cierra DoggyApp y reabre la misma configuración de prueba: el cierre y el pendiente deben seguir visibles. Devuelve la carpeta a su nombre original, espera hasta dos ciclos y comprueba que el error desaparece, el estado pasa a **Copia completada y verificada** y aparece una sola copia nueva para ese cierre. Reinicia de nuevo y confirma que ni el modo ni el estado se pierden ni se crea otra copia.

Anota fecha, sistema operativo, nombre de los archivos y resultado de cada paso. Un test Rust, Vitest o build correcto no sustituye observar la ventana Tauri, el diálogo de carpeta y los archivos en el destino.

## Revisión conjunta: proveedor, filtros, bajadas y paginación (2026-09-28)

**Entorno y alcance:** pruebas automatizadas con datos sintéticos en `TempDir` (Rust) y `jsdom` con `invoke` simulado (UI). No se añadieron datos al perfil real. Tiempos orientativos de una ejecución local, no umbrales de rendimiento.

- Rust: `source scripts/env.sh && CARGO_NET_OFFLINE=true npm test` — 23 pruebas unitarias y 143 flujos aprobados; 1 medición ignorada por defecto. Los flujos existentes cubren proveedor opcional, bajadas de precio/coste/efectivo, repetición de solicitudes, atomicidad y ausencia de mutación ante denegación.
- UI: `source scripts/env.sh && npm run test:ui` — 110 pruebas aprobadas en 18 archivos. El caso conjunto recorre 55 productos en páginas de 25/25/5, sin omisiones ni duplicados, y confirma que una bajada del 10 % afecta únicamente a los 20 productos de la categoría y proveedor filtrados. La medición opcional queda ignorada por defecto.
- Build: `source scripts/env.sh && npm run build` — TypeScript y Vite terminaron correctamente (Vite: 538 ms).
- Rust, medición aislada: `source scripts/env.sh && CARGO_NET_OFFLINE=true cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --test workflows measure_large_synthetic_product_snapshot -- --ignored --nocapture`. Con 3.000 productos, payload JSON de 735.507 bytes: consulta `SELECT * FROM products ORDER BY name` 14,40–15,65 ms; `Store::snapshot()` completo 32,08–36,36 ms; codificar JSON 20,38–21,78 ms; decodificar JSON 22,70–24,00 ms (tres muestras). La codificación y decodificación son aproximaciones del trabajo de datos; **no miden IPC Tauri**.
- UI, medición aislada: `source scripts/env.sh && DOGGYAPP_PERF=1 npm run test:ui -- tests/ui/product-price-percentage.test.tsx -t 'mide el dibujo sintético'`. Con 3.000 productos, carga de la vista inicial con `invoke` simulado: 72,04 ms; desde pulsar Productos hasta dibujar y comprobar 3.000 casillas de selección y 25 filas de catálogo: 632,09 ms (una muestra en jsdom). Incluye trabajo de React, DOM y aserciones; **no es tiempo de renderizado nativo**.

**Límites observados:** el snapshot Admin carga todos los productos sin `LIMIT`; limita movimientos a 500, ventas a 200 y otras colecciones según `src-tauri/src/db.rs`. El catálogo pagina en React a 25/50/100 filas del conjunto recibido, mientras el selector masivo dibuja todas las coincidencias y limita la selección a 1.000 IDs. Cambiar de página no consulta la base de datos de nuevo. La diferencia entre 632 ms de UI simulada y 32–36 ms de construcción del snapshot sugiere investigar el dibujo de la lista masiva, pero estas mediciones no permiten identificar el cuello de botella en la aplicación nativa ni separar el tiempo real de IPC.

**Revisión manual nativa pendiente:** en un perfil de pruebas aislado, comprobar creación y retirada del proveedor opcional, combinación de búsqueda/categoría/proveedor, vista previa y confirmación de bajada, recorrido de primera a última página y tiempos de apertura de Productos. Registrar el número de productos, equipo, tiempos y si la demora aparece antes o después de abrir la sección. No llamar a build, Vitest o jsdom «prueba visual nativa». Si esa medición identifica al snapshot/IPC como cuello de botella, preparar como paso posterior una consulta de productos paginada en Rust con total, filtros y orden estable, manteniendo la proyección segura de Empleado y las operaciones masivas por IDs; no se incorpora aquí.

## Exportar CSV: Catálogo e Inventario

**Estado:** pendiente de comprobación interactiva en Tauri con datos de prueba.

1. En sesión Admin, crea un producto con código `0007`, código de barras `00123`, nombre con acento y un precio decimal. En **Productos**, pulsa **Exportar CSV** y elige un nombre nuevo. Abre el archivo con un editor de texto: debe comenzar con `fecha_generacion_utc`, tener encabezados de catálogo y conservar literalmente los ceros iniciales, UTF-8 y decimales con coma. Excel puede convertir códigos al abrir CSV; importarlos como texto si necesitas conservar los ceros allí.
2. En **Inventario**, pulsa **Exportar CSV** y elige otro nombre nuevo. Comprueba que los encabezados sean de inventario y que existencias y mínimo tengan tres decimales. El CSV no sustituye una copia de seguridad.
3. Vuelve a pulsar **Exportar CSV** y cancela el diálogo: debe aparecer el aviso de cancelación y no debe crearse ningún archivo. Elige después un nombre que ya exista: la app debe mostrar un error y conservar intacto ese archivo.
4. Inicia sesión como Empleado: ni **Productos** ni **Inventario** deben ofrecer **Exportar CSV**. Comprueba que una invocación directa `csv_export_save` con un rol Admin falsificado en el payload también se deniega.

## Estadísticas Admin: productos por periodo

**Estado:** pendiente de comprobación interactiva en Tauri con una base de pruebas.

1. Crea dos productos activos, uno de `unidad` y otro de `kg`; registra ventas del primero en dos fechas comerciales distintas. En **Estadísticas**, cambia **Desde** y **Hasta** para incluir solo una fecha y comprueba que «Más vendidos» muestra únicamente la cantidad de esa fecha. Amplía el rango y comprueba que aumenta. El rango visible debe coincidir con las fechas elegidas.
2. Registra una devolución vigente del primero en una fecha del rango. Comprueba que «Vendidas» permanece igual y «Devueltas vigentes» cambia. Una devolución anulada deja de contar.
3. Selecciona «Activos sin ventas en el periodo» y comprueba que aparece el segundo producto con cero ventas. Registra su primera venta dentro del rango y comprueba que pasa a «Más vendidos».
4. Con varios productos vendidos, comprueba el orden descendente por cantidad vendida; para cantidades iguales, por nombre. Cambia el rango y comprueba que el orden se recalcula.
5. Elige un periodo sin ventas: «Más vendidos» muestra su estado vacío y «Activos sin ventas en el periodo» incluye los productos activos. Introduce una fecha final anterior a la inicial y comprueba el error de rango. Verifica que Empleado no ve **Estadísticas**.

Ejecutar con una base de pruebas local y una sesión Admin. Para comparar productos por debajo del mínimo, usar la unidad `unidad`; el mínimo admite solo cantidades enteras en esa unidad. En `kg` admite hasta tres decimales.

## 1. Fijar un mínimo

**Estado:** pendiente de revisión visual con `npm run tauri dev`.

1. En **Productos**, crea un producto con stock inicial cero o edita uno existente.
2. Introduce `2` en **Mínimo de stock** y guarda.
3. En **Inventario**, comprueba que aparece el producto, con `0 unidad` de existencias y `2 unidades` de mínimo.
4. Edita el producto y comprueba que el mínimo guardado vuelve a aparecer en el formulario.

**Esperado:** se muestra el mínimo persistido y el producto activo aparece si su stock es igual o inferior.

## 2. Vender hasta el mínimo

**Estado:** pendiente de revisión manual.

1. Deja el producto con stock `3`, mínimo `2`, y abre un turno de caja.
2. Comprueba que no aparece todavía en **Productos por reponer**.
3. Registra una venta de una unidad.
4. Tras el refresco de la vista, vuelve a **Inventario**.

**Esperado:** stock `2`; el producto aparece en la lista. La venta conserva su flujo actual.

## 3. Reponer por encima del mínimo

**Estado:** pendiente de revisión manual.

1. Con el producto en la lista, registra en **Inventario** una entrada de una unidad.
2. Espera el refresco que sigue al guardado.

**Esperado:** stock `3`; el producto desaparece de la lista. El movimiento de reposición sigue figurando en el historial habitual.

## 4. Desactivar el aviso

**Estado:** pendiente de revisión manual.

1. Edita el producto desde **Productos** y deja vacío **Mínimo de stock**.
2. Guarda y vuelve a **Inventario**.

**Esperado:** aunque el stock esté bajo, el producto deja de aparecer porque el mínimo queda desactivado (`NULL`).

## 5. Producto inactivo

**Estado:** pendiente; la interfaz actual no ofrece una acción para desactivar productos.

Preparar un producto inactivo en una base de pruebas antes de iniciar la app. Comprobar que no aparece en **Productos por reponer**, incluso si tiene mínimo y stock igual o inferior. No hacer esta preparación en la base de datos de trabajo.

## Productos frecuentes: configuración Admin

**Estado:** pendiente de revisión visual en la app de escritorio.

1. En **Copias y ajustes**, añade dos productos activos, cambia su orden y guarda. Comprueba el mensaje de éxito y el orden guardado.
2. Cierra y vuelve a abrir DoggyApp. Comprueba que el orden persiste.
3. Edita el nombre de la tienda, guarda y vuelve a **Copias y ajustes**. Comprueba que los productos frecuentes siguen allí.
4. Quita uno, guarda y reinicia. Comprueba que solo queda el otro.
5. Intenta añadir un noveno producto y confirma que la interfaz no lo permite. Un producto inactivo tampoco aparece en el selector.

## Productos frecuentes: Ventas

**Estado:** pendiente de revisión manual en Tauri.

1. Con un turno abierto, pulsa un producto frecuente disponible. Comprueba que aparece una sola vez en el carrito con cantidad inicial `1` y el precio correspondiente a la forma de pago; confirma que la venta se registra por el flujo habitual.
2. Deja un producto frecuente sin stock. Comprueba que su botón indica **Agotado** y no se puede pulsar.
3. Desactiva en una base de pruebas un producto configurado como frecuente. Comprueba que indica **Inactivo** y no se puede pulsar.
4. Añade un frecuente al carrito desde la búsqueda. Comprueba que el botón de la cuadrícula indica **En el carrito** y no duplica la línea; repite empezando desde la cuadrícula.
5. Comprueba los mismos estados con Admin y Empleado. Empleado no debe ver controles de configuración.
