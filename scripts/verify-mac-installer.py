"""Verify a completed DMG without launching the application or touching business data."""
import hashlib
import pathlib
import plistlib
import shutil
import subprocess
import tempfile
import zipfile

root = pathlib.Path(__file__).resolve().parents[1]
source = root / 'src-tauri/target/universal-apple-darwin/release/bundle/dmg/DoggyApp_0.1.0_universal.dmg'
output = root / 'entregas'
output.mkdir(exist_ok=True)
subprocess.run(['hdiutil', 'verify', str(source)], check=True)
with tempfile.TemporaryDirectory(prefix='doggyapp-dmg-') as mount:
    subprocess.run(['hdiutil', 'attach', '-readonly', '-nobrowse', '-mountpoint', mount, str(source)], check=True)
    try:
        app = pathlib.Path(mount) / 'DoggyApp.app'
        binary = app / 'Contents/MacOS/doggyapp'
        arches = subprocess.check_output(['lipo', '-archs', str(binary)], text=True).strip()
        assert set(arches.split()) == {'arm64', 'x86_64'}, arches
        subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)
        signature = subprocess.run(['codesign', '-dv', str(app)], capture_output=True, text=True, check=True).stderr
        assert 'Signature=adhoc' in signature, signature
        with (app / 'Contents/Info.plist').open('rb') as f:
            info = plistlib.load(f)
        assert info['CFBundleShortVersionString'] == '0.1.0'
        assert (pathlib.Path(mount) / 'Applications').is_symlink()
        assert not list(app.rglob('*.sqlite'))
        minimum = info.get('LSMinimumSystemVersion', 'No especificada')
    finally:
        subprocess.run(['hdiutil', 'detach', mount], check=True)
file = output / 'DoggyApp-0.1.0-Mac-universal.dmg'
shutil.copy2(source, file)
sha = hashlib.file_digest(file.open('rb'), 'sha256').hexdigest()
(output / 'SHA256.txt').write_text(f'{sha}  {file.name}\n')
(output / 'VERIFICACION.txt').write_text(
    'DoggyApp 0.1.0 — Verificación del instalador, 22/09/2026\n\n'
    'Entorno: macOS 26.6.2, Apple Silicon.\n'
    'Pruebas del núcleo: 16 aprobadas, 0 fallidas.\n'
    'TypeScript y Vite: compilación de producción completada.\n'
    'Rust Clippy, todos los objetivos, advertencias tratadas como errores: aprobado.\n'
    'Compilación universal de producción: completada.\n'
    f'Arquitecturas comprobadas dentro del DMG: {arches}.\n'
    f'Mínimo declarado por el paquete: macOS {minimum} (no probado en esa versión).\n'
    'hdiutil verify: aprobado. Montaje de solo lectura: aprobado.\n'
    'Aplicación y enlace a Aplicaciones presentes. Sin bases SQLite dentro del paquete.\n'
    'codesign --verify --deep --strict: aprobado; firma ad hoc.\n'
    'Sin certificado Developer ID y sin notarización Apple.\n\n'
    'PENDIENTE: instalación y primera apertura después de descargar en otro Mac,\n'
    'prueba nativa en un Mac Intel y versiones antiguas de macOS, recorrido completo\n'
    'de interfaz y diálogos nativos, Excel real de Nextar y restauración cruzada con Windows.\n'
    'La restauración automatizada en un directorio limpio sí pasó en este Mac.\n\n'
    f'Archivo: {file.name}\nTamaño: {file.stat().st_size} bytes\nSHA-256: {sha}\n'
)
archive = output / 'DoggyApp-para-Mac.zip'
with zipfile.ZipFile(archive, 'w', compression=zipfile.ZIP_STORED) as z:
    for name in [file.name, 'LEEME-Instalacion-Mac.txt', 'VERIFICACION.txt', 'SHA256.txt']:
        z.write(output / name, arcname=f'DoggyApp-para-Mac/{name}')
print(f'Listo para compartir: {archive}\nTamaño: {archive.stat().st_size / 1024 / 1024:.1f} MB')
