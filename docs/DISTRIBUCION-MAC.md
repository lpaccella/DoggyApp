# Distribución de DoggyApp para Mac

El entregable para compartir se coloca en `entregas/`. Los datos activos del negocio no se incluyen en el instalador.

## Regenerar

Con Node 22, Rust y las herramientas de desarrollo de Apple instalados:

```sh
npm ci
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --locked
npm run tauri build -- --target universal-apple-darwin --bundles dmg --ci
```

En este equipo las herramientas se instalaron dentro del proyecto. Ejecuta primero `source scripts/env.sh` desde la raíz si quieres usar esas herramientas. Esa ruta local de Node corresponde a este Mac Apple Silicon; no es un requisito para los usuarios del instalador.

El paquete universal contiene `arm64` y `x86_64`. Tener ambas arquitecturas compiladas no demuestra que la instalación y todos los flujos hayan sido probados en ambos tipos de equipo. El registro concreto está en `entregas/VERIFICACION.txt`.

## Firma y primera apertura

Esta distribución de prueba no tiene certificado Developer ID ni notarización de Apple. No se contrató ningún servicio ni se configuraron credenciales. El proyecto configura firma ad hoc (`signingIdentity: "-"`) para sellar los archivos del paquete. No equivale a una identidad certificada por Apple.

Entrega también `LEEME-Instalacion-Mac.txt`. Para una futura distribución sin avisos de desarrollador no identificado, se necesita configurar la firma y notarización con credenciales del propietario. Referencias oficiales:

- https://v2.tauri.app/distribute/dmg/
- https://v2.tauri.app/distribute/sign/macos/
- https://support.apple.com/es-mx/102445
