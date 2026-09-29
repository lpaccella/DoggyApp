# Instalador Windows x64

Se usa NSIS con asistente en español, instalación para el usuario actual y WebView2 completo incluido (`offlineInstaller`). La configuración específica está en `src-tauri/tauri.windows.conf.json`. Los instaladores no incluyen datos activos ni archivos de prueba.

## Compilar en Windows

Instalar Node 22, Rust MSVC y los requisitos oficiales de Tauri (Microsoft C++ Build Tools y WebView2). Desde la raíz:

```powershell
npm ci
cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --locked
npm run tauri build -- --target x86_64-pc-windows-msvc --bundles nsis --ci
```

La primera preparación necesita internet para dependencias y WebView2. La instalación final incluye WebView2 para permitir instalar sin descargarlo.

## Compilación cruzada realizada en este Mac

Herramientas aisladas dentro de `.tools`, sin Docker ni servicios externos de compilación:

- Rust 1.98.1 y objetivo `x86_64-pc-windows-msvc`.
- cargo-xwin 0.23.1; Microsoft SDK/CRT descargados a `.tools/xwin-cache`.
- LLVM/LLD 23.1.1, NSIS makensis 3.12, Z3 5.1.0 y Zstd 1.5.7, obtenidos de los paquetes públicos de Homebrew y comprobados con SHA-256 antes de su reubicación local.
- Los scripts auxiliares de preparación están en `.tools/fetch-windows-tools.py` y `.tools/prepare-windows-tools.py`. Estos archivos locales no se incluyen en la entrega ni en el control de versiones.

```sh
source scripts/env-windows-cross.sh
npm run tauri build -- --runner cargo-xwin --target x86_64-pc-windows-msvc --bundles nsis --ci
```

El lanzador local `.tools/windows-bin/makensis` restablece la ruta `NSISDIR` de la instalación aislada, ya que Tauri elimina esa variable antes de invocar NSIS. No cambia el contenido del instalador ni escribe en Homebrew.

La compilación cruzada no sustituye una prueba de instalación, ejecución y restauración en Windows. Revisar el registro de la entrega para distinguir verificaciones realizadas de pendientes.

## Entrega piloto 0.1.1

Después de compilar, `python3 scripts/verify-windows-installer.py` extrae y comprueba el NSIS y prepara `entregas/windows/piloto-0.1.1/`. Allí están el instalador, su SHA-256, la verificación, un ZIP y 12 partes de hasta 20 MB con un archivo `.cmd` para reconstruir el instalador en Windows. Las partes evitan el límite de tamaño observado en la carpeta compartida de la VM; hay que copiarlas a una carpeta local antes de unirlas.

La versión 0.1.1 solo cambia la identificación de versión respecto del último instalador de prueba que el usuario confirmó funcional en su VM. Pasaron 117 pruebas de UI, 23 unitarias Rust y 152 de integración Rust; una prueba de cada suite quedó omitida. El instalador concreto 0.1.1 se compiló y verificó en macOS. Su instalación, actualización desde 0.1.0 y funcionamiento en el equipo del comercio siguen pendientes de comprobación nativa. Antes de actualizar una tienda con datos, conservar una copia `.petbackup` fuera del equipo.

## Actualización de borrado de productos · 2026-09-29

Esta compilación conserva el número de versión `0.1.1`, pero incluye la selección, vista previa, confirmación y limpieza de importaciones al borrar el último producto elegible. Se entrega separada del piloto anterior en `entregas/Windows/actualizacion-borrado-productos-2026-09-29/`. El verificador admite `--output-dir` y `--tag` para no sobrescribir la entrega previa. Pasaron 23 pruebas unitarias Rust, 172 flujos Rust, 126 pruebas UI y el build; hubo una prueba ignorada en cada suite. El NSIS se compiló y verificó en macOS. La instalación, el borrado con una base de ensayo y la reimportación en Windows x64 siguen pendientes; usar `tests/manual/eliminacion-productos.md` antes de aplicarlo a datos comerciales.

## Comprobación en un PC antes de uso real

1. Instalar en un usuario de prueba de Windows x64. Comprobar primera apertura, incluyendo un equipo sin WebView2 previo y con internet desconectado.
2. Configurar moneda, crear un producto, registrar entrada y abrir caja.
3. Registrar una venta con doble clic: una sola venta y una sola reducción de stock.
4. Devolver parte de la venta y revisar historial y efectivo.
5. Reiniciar DoggyApp y comprobar persistencia.
6. Importar el Excel sintético: dos filas válidas y cuatro errores sin longitud de barras; repetir el archivo y comprobar el rechazo.
7. Restaurar en Windows una copia creada en Mac y comprobar registros, configuración y adjuntos. Repetir Windows → Mac.
8. Comprobar desinstalación/reinstalación sin pérdida de datos y actualización sobre una instalación anterior.

No tiene firma Authenticode ni certificado de editor. No se contrató ningún servicio de firma. No se deben desactivar las protecciones de Windows para distribuirlo.

Referencias oficiales: https://v2.tauri.app/distribute/windows-installer/ y https://v2.tauri.app/start/prerequisites/ .
