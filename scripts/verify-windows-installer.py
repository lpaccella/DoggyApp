"""Verify and package the built Windows x64 NSIS installer for a pilot release."""
import argparse
from datetime import date
from pathlib import Path
import hashlib
import json
import re
import shutil
import struct
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--output-dir', type=Path, help='Separate delivery directory, relative to the repository root')
parser.add_argument('--tag', default='piloto', help='Suffix for the installer and ZIP names')
parser.add_argument('--release-note', default='', help='Short description to include in the delivery readme')
args = parser.parse_args()
VERSION = json.loads((ROOT / 'src-tauri/tauri.conf.json').read_text())['version']
RELEASE = ROOT / 'src-tauri/target/x86_64-pc-windows-msvc/release'
SOURCE = RELEASE / f'bundle/nsis/DoggyApp_{VERSION}_x64-setup.exe'
APP = RELEASE / 'doggyapp.exe'
SCRIPT = (RELEASE / 'nsis/x64/installer.nsi').read_text(encoding='utf-8-sig')
RUNTIME = Path(re.search(r'!define WEBVIEW2INSTALLERPATH "([^"]+)"', SCRIPT).group(1))
OUTPUT = ROOT / args.output_dir if args.output_dir else ROOT / f'entregas/windows/piloto-{VERSION}'
INSTALLER = OUTPUT / f'DoggyApp-{VERSION}-Windows-x64-{args.tag}.exe'
PARTS_DIR = OUTPUT / 'partes'


def sha256(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def pe_header(path):
    with path.open('rb') as stream:
        assert stream.read(2) == b'MZ', path
        stream.seek(0x3c)
        offset = struct.unpack('<I', stream.read(4))[0]
        stream.seek(offset)
        assert stream.read(4) == b'PE\0\0', path
        machine = struct.unpack('<H', stream.read(2))[0]
        stream.seek(offset + 24)
        return machine, struct.unpack('<H', stream.read(2))[0]


assert SOURCE.is_file() and APP.is_file() and RUNTIME.is_file()
assert pe_header(APP) == (0x8664, 0x20b), 'La app debe ser PE32+ x64'
assert pe_header(SOURCE) == (0x14c, 0x10b), 'El lanzador NSIS debe ser PE32 x86'
for marker in (
    '!define INSTALLMODE "currentUser"',
    '!define ARCH "x64"',
    '!insertmacro MUI_LANGUAGE "Spanish"',
    '!define INSTALLWEBVIEW2MODE "offlineInstaller"',
):
    assert marker in SCRIPT, marker
assert RUNTIME.stat().st_size > 100_000_000, 'Falta WebView2 offline'

with tempfile.TemporaryDirectory(prefix='doggyapp-nsis-', dir=ROOT / '.tools') as directory:
    extracted = Path(directory)
    subprocess.run(['unar', '-q', '-o', str(extracted), str(SOURCE)], check=True)
    apps = list(extracted.rglob('doggyapp.exe'))
    webviews = list(extracted.rglob('MicrosoftEdgeWebView2RuntimeInstaller.exe'))
    assert len(apps) == len(webviews) == 1
    built = APP.read_bytes()
    assert built.count(b'_TYPE_VAR_UNK') == 1
    assert built.replace(b'_TYPE_VAR_UNK', b'_TYPE_VAR_NSS') == apps[0].read_bytes(), 'La app incluida no coincide'
    assert sha256(RUNTIME) == sha256(webviews[0]), 'WebView2 incluido no coincide'
    assert not list(extracted.rglob('*.sqlite')), 'El paquete contiene una base SQLite'

OUTPUT.mkdir(parents=True, exist_ok=True)
source_hash = sha256(SOURCE)
if INSTALLER.exists():
    assert sha256(INSTALLER) == source_hash, 'Ya existe una entrega distinta para esta versión'
else:
    shutil.copy2(SOURCE, INSTALLER)
assert sha256(INSTALLER) == source_hash
PARTS_DIR.mkdir(exist_ok=True)
parts = []
with INSTALLER.open('rb') as stream:
    number = 1
    while block := stream.read(20_000_000):
        part = PARTS_DIR / f'{INSTALLER.name}.part{number:03d}'
        if part.exists():
            assert part.read_bytes() == block, f'Parte ya existente distinta: {part.name}'
        else:
            part.write_bytes(block)
        parts.append(part)
        number += 1
combined = hashlib.sha256()
for part in parts:
    with part.open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            combined.update(block)
assert combined.hexdigest() == source_hash
assert sum(part.stat().st_size for part in parts) == INSTALLER.stat().st_size

joiner = PARTS_DIR / 'Unir-DoggyApp-Piloto.cmd'
joined_names = '+'.join(f'"{part.name}"' for part in parts)
joiner.write_text(
    '@echo off\r\nsetlocal\r\ncd /d "%~dp0"\r\n'
    f'copy /b {joined_names} "{INSTALLER.name}" >nul\r\n'
    'if errorlevel 1 (\r\n  echo No se pudieron unir todas las partes.\r\n  pause\r\n  exit /b 1\r\n)\r\n'
    f'powershell -NoProfile -Command "$hash=(Get-FileHash -LiteralPath \'{INSTALLER.name}\' -Algorithm SHA256).Hash; if ($hash -ne \'{source_hash}\') {{ exit 1 }}"\r\n'
    'if errorlevel 1 (\r\n  echo El SHA-256 no coincide. No ejecutes el instalador.\r\n  pause\r\n  exit /b 1\r\n)\r\n'
    'echo Instalador reconstruido y SHA-256 correcto.\r\n'
    'pause\r\n', encoding='ascii', newline='')
(OUTPUT / 'SHA256.txt').write_text(f'{source_hash}  {INSTALLER.name}\n', encoding='utf-8')
(PARTS_DIR / 'LEEME-PARTES.txt').write_text(
    f'DoggyApp {VERSION} - {args.tag} Windows x64\n\n'
    'Copia todas las partes y Unir-DoggyApp-Piloto.cmd a una carpeta LOCAL de Windows.\n'
    'Copia las partes una a una o en grupos pequenos si la carpeta compartida tiene limite.\n'
    'Ejecuta el .cmd desde esa carpeta local; comprobara el SHA-256.\n'
    'No unas las partes en la carpeta de red ni las mezcles con entregas anteriores.\n'
    f'SHA-256 esperado: {source_hash}\n', encoding='utf-8')
(OUTPUT / 'LEEME-PILOTO.txt').write_text(
    f'DoggyApp {VERSION} - instalador {args.tag} para Windows x64\n\n'
    + (f'{args.release_note}\n\n' if args.release_note else '')
    + 'Instalacion por usuario, asistente en espanol y WebView2 incluido para instalar sin descarga.\n'
    'Si actualizas una tienda con datos, crea antes una copia .petbackup y guardala fuera del equipo.\n'
    'Cierra DoggyApp y ejecuta el instalador sobre la instalacion anterior; no borres la carpeta de datos.\n'
    'Si es una tienda nueva, configura la cuenta Admin, la moneda y el destino de copias antes de operar.\n'
    'Comprueba en ese Windows la apertura, una venta de prueba, persistencia tras reiniciar y una copia.\n'
    'El instalador no tiene firma Authenticode; no desactives las protecciones de Windows.\n'
    f'Compara el SHA-256 del .exe con SHA256.txt: {source_hash}\n', encoding='utf-8')
(OUTPUT / 'VERIFICACION.txt').write_text(
    f'DoggyApp {VERSION} - Windows x64 - {date.today().isoformat()}\n\n'
    'Comprobado en macOS por este verificador:\n'
    '- Cabeceras PE de la app x64 y el lanzador NSIS.\n'
    '- Script NSIS: x64, asistente en espanol, usuario actual, WebView2 offline.\n'
    '- App y WebView2 extraidos del instalador y comparados con la compilacion.\n'
    '- Sin bases SQLite en el paquete.\n'
    '- SHA-256 de cada parte reunida coincide con el instalador.\n'
    '- Integridad del ZIP comprobada.\n\n'
    'La instalacion y ejecucion de esta version concreta en Windows requieren prueba nativa.\n'
    'No hay firma Authenticode.\n'
    f'Tamano instalador: {INSTALLER.stat().st_size} bytes\n'
    f'SHA-256 instalador: {source_hash}\n', encoding='utf-8')
archive = OUTPUT / f'DoggyApp-{VERSION}-Windows-x64-{args.tag}.zip'
with zipfile.ZipFile(archive, 'w', compression=zipfile.ZIP_STORED) as bundle:
    for item in (INSTALLER, OUTPUT / 'LEEME-PILOTO.txt', OUTPUT / 'VERIFICACION.txt', OUTPUT / 'SHA256.txt'):
        bundle.write(item, arcname=f'DoggyApp-{VERSION}-Windows-x64-{args.tag}/{item.name}')
with zipfile.ZipFile(archive) as bundle:
    assert bundle.testzip() is None
print(f'Instalador: {INSTALLER}')
print(f'ZIP: {archive}')
print(f'Partes: {len(parts)} en {PARTS_DIR}')
print(f'SHA-256: {source_hash}')
