# Eliminación de productos importados: prueba manual con base de ensayo

**Estado (2026-09-29):** pendiente de recorrido interactivo completo en una instalación de prueba. No usar datos reales de tienda. La instancia Tauri aislada arrancó en macOS, pero la herramienta de interfaz no ofreció acceso a su ventana; los resultados de los pasos siguientes son criterios observables, no resultados manuales ya constatados. Windows no se ejecutó y queda pendiente.

## Preparar y comprobar el aislamiento

Desde la raíz del repositorio, crear un identificador nuevo y conservar la ruta impresa para repetir la prueba en el mismo perfil. El Excel del repositorio es sintético; copiarlo al directorio temporal para que ningún paso toque otros archivos.

```sh
qa_directory="$(mktemp -d /private/tmp/doggyapp-product-delete-XXXXXX)"
qa_config="$qa_directory/qa.conf.json"
qa_id="com.doggyapp.deleteqa.$(date +%Y%m%d%H%M%S)"
printf '{"identifier":"%s"}\n' "$qa_id" > "$qa_config"
cp tests/fixtures/catalogo-sintetico.xlsx "$qa_directory/catalogo-ensayo.xlsx"
printf 'Perfil: %s\nConfiguración: %s\nExcel: %s\n' "$qa_id" "$qa_config" "$qa_directory/catalogo-ensayo.xlsx"
source scripts/env.sh
npm run tauri dev -- --config "$qa_config" --no-watch
```

Antes de crear una cuenta o importar, comprobar en **Copias y ajustes → Ubicación local de los datos** que la ruta contiene exactamente el `qa_id` impreso. Si no coincide, cerrar la instancia y detener la prueba. Crear Admin y configurar una moneda solo en este perfil; introducir y guardar las credenciales y el código de recuperación fuera de este documento. No reutilizar el perfil `com.doggyapp.local` ni una copia `.petbackup` comercial. No borrar automáticamente la base de ensayo: conservarla hasta revisar el resultado.

## Recorrido y resultados observables

| Paso | Acción en la instancia de ensayo | Resultado que debe observarse |
| --- | --- | --- |
| 1. Importar | En **Importar Excel**, elegir `catalogo-ensayo.xlsx`, hoja `Productos`, separador decimal `,` y asignar las columnas 1 a 8 a nombre, código, barras, categoría, venta, coste, unidad y saldo inicial. Revisar la vista previa y confirmar. | La vista previa indica **2 filas válidas** y **4 con errores**. Se crean solo los 2 productos válidos; aparecen en Productos e Importaciones anteriores. |
| 2. Duplicado inicial | Intentar previsualizar la misma hoja del mismo archivo otra vez. | La app rechaza la carga duplicada y conserva los 2 productos. |
| 3. Filtros y selección | En **Productos → Tu catálogo**, buscar por texto/código, categoría y **Sin proveedor**. Marcar un producto, cambiar de filtro o página, marcar el otro y volver al primer filtro. Probar también **Seleccionar resultados** con una coincidencia oculta en otra página si se amplía el catálogo sintético. | Las casillas y el contador conservan los 2 IDs seleccionados; coincidencias y seleccionados totales son cifras distintas cuando un filtro oculta un producto. **Seleccionar resultados** incluye todas las coincidencias filtradas, no solo la página actual. |
| 4. Revisar y cancelar | Pulsar **Revisar borrado**. Primero cancelar la vista previa; repetir y cancelar el diálogo **Borrar definitivamente**. | La vista previa indica **Se borrarán 2 productos** y no muestra bloqueados. Ninguna cancelación borra filas ni limpia la selección; para confirmar después se solicita una vista previa nueva. |
| 5. Borrar todos | Volver a revisar y aceptar explícitamente el diálogo de borrado. Regresar a Importaciones anteriores. | Los 2 productos desaparecen del catálogo, la selección queda en cero y desaparece el registro de esa importación. No queda un producto a medio borrar. |
| 6. Reimportar | Elegir de nuevo exactamente `catalogo-ensayo.xlsx`, hoja `Productos`, con el mismo mapeo; confirmar. | La carga vuelve a aceptar las 2 filas válidas y crea 2 productos. Un nuevo intento inmediato del mismo archivo vuelve a rechazarse como duplicado. |
| 7. Crear actividad posterior | En **Inventario → Registrar movimiento**, elegir uno de los productos reimportados, tipo **Ajuste**, cantidad `1` y motivo `Actividad posterior de ensayo`. Guardar y comprobar su historial. | Solo ese producto tiene un movimiento posterior al saldo inicial de importación. Anotar sus códigos para distinguirlo del producto sin actividad. |
| 8. Bloqueo | En Productos, seleccionar ambos y pulsar **Revisar borrado**. | La vista previa identifica al producto con movimiento como bloqueado, indica el motivo **Tiene movimientos de inventario** y dice que no se borrará ningún producto de esa selección. No ofrece el botón de confirmación definitiva; ambos productos permanecen. |
| 9. Borrado parcial | Quitar de la selección el producto protegido, volver a revisar y confirmar el borrado del otro. Intentar de nuevo importar el mismo archivo. | Se borra solo el producto sin actividad; el protegido y su movimiento permanecen. El registro `imports` y su fingerprint se conservan, por lo que la nueva importación sigue bloqueada como duplicada. |

Anotar fecha, versión/commit, sistema operativo, identificador `qa_id`, códigos de los dos productos, resultado de cada paso y cualquier mensaje de error literal. Si se usa una venta en vez del ajuste del paso 7, abrir antes una caja de ensayo y comprobar que la vista previa muestra el motivo **Tiene ventas**. No usar una venta real.

## Evidencia obtenida en esta sesión

- macOS (`Darwin`), 2026-09-29. `source scripts/env.sh && CARGO_NET_OFFLINE=true npm test`: **23 unitarias y 172 flujos aprobados**, 1 medición ignorada; 0 fallos.
- `source scripts/env.sh && npm run test:ui`: **126 pruebas aprobadas en 20 archivos**, 1 prueba omitida; 0 fallos. `tests/ui/product-delete.test.tsx` cubre selección, bloqueos, cancelación, error, vista previa caducada y refresco tras éxito mediante `invoke` simulado.
- `source scripts/env.sh && npm run build`: TypeScript y Vite finalizaron correctamente.
- Intento nativo aislado: configuración `/private/tmp/doggyapp-delete-qa-8doojf/qa.conf.json`, identificador `com.doggyapp.deleteqa.20260929130635`. El primer arranque quedó bloqueado por `listen EPERM` en `127.0.0.1:1420`; con permiso para el servidor local, Vite quedó listo y Cargo ejecutó `target/debug/doggyapp`. Se creó `~/Library/Application Support/com.doggyapp.deleteqa.20260929130635/`, separado de `com.doggyapp.local`. La instancia se cerró al terminar.
- Límite: la herramienta de interfaz devolvió `apps: []` y no permitió seleccionar la ventana Tauri. **No se ejecutaron los pasos interactivos 1–9**, no se creó una cuenta ni se importó o borró ningún producto en esa ventana. Las suites automatizadas no sustituyen este recorrido. **Windows permanece pendiente** de una instalación de prueba en ese sistema.
