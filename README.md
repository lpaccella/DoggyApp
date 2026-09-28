# DoggyApp

Aplicación de escritorio para gestionar una tienda de mascotas. La interfaz usa React y Vite; la lógica y los datos locales usan Tauri, Rust y SQLite.

## Continuar el proyecto en otro ordenador

1. Clonar este repositorio.
2. Instalar Node.js y Rust, junto con los requisitos de Tauri para el sistema operativo.
3. En la raíz del proyecto, ejecutar `npm ci` y `npm run tauri dev`.

`npm run test:ui` ejecuta las pruebas de interfaz y `npm test` las pruebas de Rust.

Este repositorio contiene el código y los archivos necesarios para reconstruir la aplicación. Los datos de la tienda no se guardan en Git: se trasladan con una copia `.petbackup` creada y restaurada desde DoggyApp. Los ajustes propios de cada equipo, como las credenciales de Telegram, se configuran por separado.
