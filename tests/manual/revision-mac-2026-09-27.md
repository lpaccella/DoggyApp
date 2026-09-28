# Revisión Mac de las mejoras 1–19 · 27-09-2026

## Alcance y aislamiento

- Se usaron pruebas Rust con `tempfile`, PDFs sintéticos y un almacén de prueba en `/private/tmp/doggyapp-review-export-data`. No se modificaron datos comerciales.
- La instancia Tauri de prueba usó la configuración temporal `/private/tmp/doggyapp-review-tauri.conf.json`, identificador `com.doggyapp.qa.review` y puerto `1421`. `lsof` confirmó que su `instance.lock` estaba en `~/Library/Application Support/com.doggyapp.qa.review/`. Se cerró al terminar; el puerto dejó de estar en escucha.
- No se cambió código de aplicación ni dependencias. No se verificó Windows.

## Comandos

| Estado | Comando | Evidencia |
| --- | --- | --- |
| **Pasó** | `source scripts/env.sh && CARGO_NET_OFFLINE=true npm test` | 23 unitarios y 133 de integración; 0 fallos. Los tests de `src-tauri/tests/workflows.rs` incluyen permisos, producto, mínimo, ventas, devoluciones, favoritos, estadísticas, CSV y copia/restauración. |
| **Pasó** | `source scripts/env.sh && npm run build` | `tsc` y Vite 7.3.6 completaron el build. |
| **Pasó** | `source scripts/env.sh && npm run test:ui` | 15 archivos, 95 pruebas; 0 fallos. |
| **Pasó** | `source scripts/env.sh && npm run tauri dev -- --config /private/tmp/doggyapp-review-tauri.conf.json --no-watch` | Vite respondió HTTP 200 en `127.0.0.1:1421`; Cargo compiló y ejecutó `target/debug/doggyapp` con el perfil aislado. |

## Recorrido y artefactos de prueba

| Caso | Estado | Evidencia y límite |
| --- | --- | --- |
| Producto y mínimo | **Pasó automatizado / pendiente nativo** | Pasaron `product_create_edit_prices_and_preserve_omitted_values`, `stock_minimum_save_creates_edits_clears_and_replays_idempotently` y sus rechazos; no se pudo operar la ventana de prueba. |
| Venta y devolución | **Pasó automatizado / pendiente nativo** | Pasaron `duplicate_sale_changes_stock_and_cash_once`, `partial_returns_preserve_cents_and_reject_overreturn` y las pruebas de reversión; no se pudo recorrer el formulario Mac. |
| Favoritos | **Pasó automatizado / pendiente nativo** | `quick_products_permissions_validation_settings_restart_and_restore` y las pruebas UI de carrito/orden pasaron; no se comprobó visualmente la cuadrícula Mac. |
| Estadísticas | **Pasó automatizado y PDF sintético / pendiente nativo** | Pasaron el cálculo por cinco periodos, la ganancia desconocida y el filtro por producto. Ocho PDFs A4 sintéticos de una página mostraron su vista y rango; la diaria conservó «Desconocida» y dos líneas sin coste. |
| CSV | **Pasó en almacén de prueba / pendiente diálogo nativo** | `export::save` generó `/private/tmp/doggyapp-review-exports/catalogo.csv` e `inventario.csv`. Ambos son UTF-8 con tres filas y CRLF; conservan `0007`, `00123` y `Café; "sol"`. El catálogo contiene `123,45` y el inventario `1,500`/mínimo `0,250`. Pasó la denegación al Empleado en workflows; no se abrió el diálogo de guardar. |
| Impresión | **Pasó PDF sintético / pendiente impresión nativa** | Con CSS real se revisaron movimientos: 32 páginas, 501 códigos únicos, encabezado en todas y ninguna vacía; ventas: 12 páginas, 205 filas/referencias, encabezado en todas y ninguna vacía; estadísticas: ocho PDFs de una página, solo la vista seleccionada. Se inspeccionaron páginas iniciales, intermedias y finales de los reportes largos. Ninguno procede del diálogo de DoggyApp. |
| Copia/restauración | **Pasó en almacén de prueba / pendiente diálogo nativo** | Tras completar un fixture de inventario consistente, `Store::backup` creó un `.petbackup` con `manifest.json`, `config.json` y `data.sqlite`, sin miembros corruptos. `Store::restore` en otro almacén devolvió código `0007`, stock `1500` y mínimo `250`. También pasaron los workflows de copia/restauración. La primera tentativa con un producto insertado directamente sin movimiento fue rechazada correctamente por el validador de consistencia; se corrigió el fixture de prueba, no la app. |

## Límite del recorrido nativo

La herramienta de interfaz devolvió `apps: []` incluso con la instancia aislada ejecutándose. `System Events` rechazó AppleScript con `-25211` (sin permiso de accesibilidad). La revisión automática rechazó una captura de pantalla completa porque podía incluir contenido privado ajeno a DoggyApp; no se intentó eludir ese rechazo. Por ello no se pudo pulsar controles, revisar la vista previa de impresión ni guardar PDFs desde Tauri. Los casos nativos anteriores permanecen **pendientes** y el criterio de recorrido manual completo no está cumplido.

## Defectos y cambios

No se reprodujo un defecto de las mejoras en los tests ni en los artefactos de prueba. **Archivos de aplicación corregidos: ninguno.** Este archivo registra la revisión.
