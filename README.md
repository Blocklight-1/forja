<div align="center">

<img src="crates/app/assets/forja.png" width="112" alt="Logo de Forja">

# Forja

**Un editor de código completo que cabe en 40 MB de memoria.**

Escrito en Rust, nativo y sin navegador dentro: abre al instante, no gasta CPU en reposo<br>
y aun así trae lenguajes, git, terminal, chat con IA, extensiones y visores para casi todo.

[![Licencia: PolyForm Noncommercial](https://img.shields.io/badge/licencia-PolyForm%20Noncommercial-5b6cff)](LICENSE.md)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0a74da?logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/hecho%20con-Rust-b7410e?logo=rust&logoColor=white)
![RAM](https://img.shields.io/badge/RAM%20en%20reposo-38%20MB-2ea043)
[![Compilación](https://github.com/Blocklight-1/forja/actions/workflows/ci.yml/badge.svg)](https://github.com/Blocklight-1/forja/actions/workflows/ci.yml)

[Descargar](https://github.com/Blocklight-1/forja/releases/latest) ·
[Qué trae](#qué-trae) ·
[Compilarlo](#compilarlo) ·
[Avisar de un fallo](#avisar-de-un-fallo)

<br>

<img src="docs/capturas/editor.png" alt="Forja con un archivo de Rust abierto" width="900">

</div>

---

## Por qué

La mayoría de los editores modernos llevan un navegador entero dentro y se comen cientos de megas antes de abrir un solo archivo. Forja dibuja su interfaz directamente con la GPU (egui sobre OpenGL), así que:

| | Forja |
|---|---|
| Memoria al abrir un proyecto | **38 MB** (ventana pequeña) · **46 MB** maximizada |
| CPU en reposo | **0 %**: no repinta si no pasa nada |
| Archivo de 100 000 líneas | se abre en menos de 1,5 s y se mueve fluido |
| Visores (PDF, web, imágenes, hexadecimal, CSV) | **0 MB** mientras están cerrados; al cerrarlos lo devuelven todo |
| Tamaño | un solo `forja.exe` de 35 MB, sin instalador |

Cada versión se mide igual (`medir-ram.ps1`, `prueba-larga.ps1`) y no se publica si la memoria sube.

## Qué trae

<table>
<tr>
<td width="50%" valign="top">

### ✏️ Editor
- Varios cursores, selección en columna, `Ctrl+D`
- Plegado, ajuste de línea, paréntesis de colores
- Buscar y reemplazar con expresiones regulares, en el archivo o en todo el proyecto
- Editor dividido, mapa de símbolos, historial local de cada archivo
- Codificaciones (UTF‑8, UTF‑16, Windows‑1252) y archivos enormes
- Atajos configurables, también los del propio editor

</td>
<td width="50%" valign="top">

### 🧠 Lenguajes
- Cualquier lenguaje con servidor LSP: errores, autocompletado, ir a definición, renombrar, referencias, formatear, arreglos rápidos, pistas en línea
- Resaltado para unos 200 lenguajes
- Extensiones de color y gramáticas del formato `.vsix`

</td>
</tr>
<tr>
<td valign="top">

### 🌿 Git y GitHub
- Cambios, diferencias lado a lado, commit, ramas, push y pull
- Marcas en el margen y autor de cada línea
- **El mensaje del commit lo escribe la IA**
- Publicar el proyecto en GitHub y clonar tus repositorios

</td>
<td valign="top">

### 🤖 Chat con IA
- Claude, OpenAI, Gemini, Mistral, DeepSeek, Groq, NVIDIA NIM, OpenRouter, Ollama en local y cualquier API compatible con OpenAI
- Un agente que lee, busca, edita (con tu permiso) y ejecuta en la terminal de Forja
- Modos de permisos, conversaciones guardadas y adjuntos

</td>
</tr>
<tr>
<td valign="top">

### 🖥️ Terminal y tareas
- Terminal de verdad (ConPTY), con colores y programas a pantalla completa, también con ratón
- Tareas de Cargo, Flutter, Gradle y npm con un clic

</td>
<td valign="top">

### 🔎 Visores
- **PDF** (con contraseñas), **imágenes**, **web**
- **CSV** como tabla editable
- **Hexadecimal** para binarios de cualquier tamaño
- **Peticiones `.http`** con la respuesta al lado
- **Seguir registros** en vivo

</td>
</tr>
</table>

<div align="center">
<img src="docs/capturas/csv.png" alt="Un CSV abierto como tabla, ordenado por unidades" width="440">
<img src="docs/capturas/http.png" alt="Una petición .http con su respuesta al lado" width="440">
<br>
<img src="docs/capturas/hex.png" alt="El visor hexadecimal" width="440">
<img src="docs/capturas/oscuro.png" alt="Forja en modo oscuro" width="440">
</div>

Y además: paleta de órdenes, pendientes (TODO/FIXME) del proyecto, sesión por carpeta, modo restringido para carpetas en las que aún no confías, modo portátil (todo en una carpeta junto al exe), extensiones con código en WebAssembly aislado y una guía completa con `F1`.

## Descargar

Baja `forja.exe` de la [última versión](https://github.com/Blocklight-1/forja/releases/latest) y ábrelo. La primera vez, una guía corta te deja elegir el aspecto y ofrece **instalarla** en tu usuario (menú Inicio, «Abrir con» y desinstalar desde Configuración › Aplicaciones; sin administrador). También funciona suelta o en modo portátil.

- **Aviso de SmartScreen**: `forja.exe` no está firmado (un certificado cuesta cientos de euros al año), así que Windows puede decir «Windows protegió su PC». Pulsa **Más información › Ejecutar de todas formas**. Si prefieres no fiarte, compílalo tú (abajo).
- **Actualizaciones**: al abrir, Forja mira si hay una versión nueva y, si la hay, la campana ofrece **Actualizar** (comprueba la huella del archivo antes de cambiarlo; tus ajustes no se tocan). Se quita en Ajustes › General.

> **Windows 10 y 11**: es donde se prueba Forja. **Linux: experimental y sin garantías.** Se compila y pasa los tests en GitHub, pero nadie lo ha probado en una ventana de verdad, y aún **no trae el visor web** (páginas, SVG y vista de HTML). Si lo usas, cuéntanos qué tal.
>
> Forja se ofrece **tal cual, sin garantías** de ningún tipo (ver la [licencia](LICENSE.md)).

## Compilarlo

Hace falta [Rust](https://rustup.rs) estable (1.88 o más nuevo) y Git.

```powershell
git clone https://github.com/Blocklight-1/forja
cd forja
.\compilar.ps1          # pasa los tests y compila en release
.\target\release\forja.exe
```

En Linux (experimental), con las librerías de la ventana y los diálogos (en Ubuntu: `sudo apt install libgtk-3-dev libxkbcommon-dev libssl-dev`), `cargo build --release` y `./target/release/forja`.

<details>
<summary>Cómo está organizado</summary>

| Crate | Qué hace |
|---|---|
| `app` | La ventana (eframe/egui): editor, paneles, visores, ajustes |
| `core` | El texto (ropey), cursores, deshacer y plegado |
| `syntax` | Resaltado (syntect) y gramáticas de extensiones |
| `lsp` | Cliente genérico de servidores de lenguaje |
| `agent` | Chat y agente con varios proveedores de IA |
| `tasks` | Terminal (portable-pty + vt100) y tareas |
| `config` | Ajustes, apariencia y proveedores |

Las decisiones de diseño, las mediciones y lo pendiente están en [ARQUITECTURA.md](ARQUITECTURA.md).
</details>

## Extensiones

Forja lee temas, gramáticas y fragmentos de extensiones `.vsix`, y ejecuta extensiones propias escritas en cualquier lenguaje que compile a WebAssembly, aisladas y con permisos. En [`ejemplos/`](ejemplos) hay dos para empezar, y la guía (`F1` › Crear una extensión) lo explica paso a paso.

## Avisar de un fallo

- Abre un [aviso en GitHub](https://github.com/Blocklight-1/forja/issues/new/choose), o
- escribe a **pepelacor847@gmail.com**.

Cuenta qué hacías, qué esperabas y qué pasó; una captura ayuda mucho. Si quieres contribuir, mira [CONTRIBUTING.md](CONTRIBUTING.md).

## Licencia

[PolyForm Noncommercial 1.0.0](LICENSE.md): puedes usar, estudiar, cambiar y compartir Forja para cualquier fin **no comercial**. Para un uso comercial, escribe al autor. Forja incluye software, fuentes e iconos de terceros con sus propias licencias libres (listadas en `crates/app/assets/licencias.txt` y en Ajustes › Acerca de); los iconos son de [Phosphor](https://phosphoricons.com).
