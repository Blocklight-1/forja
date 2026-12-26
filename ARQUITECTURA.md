# Forja: editor de código en Rust

Objetivo: sustituir a VS Code en el uso real de este PC (cualquier lenguaje de programación, Markdown y chat con agente) gastando entre 150 y 300 MB de RAM en lugar de ~1 GB. El nombre es provisional.

Fuera del alcance: Remote SSH/WSL, Live Share y notebooks. Las extensiones sí entran (decidido el 20-12-2026); cómo serán está por decidir en entrevista.

## Decisiones

| Tema | Elección | Por qué |
|---|---|---|
| Interfaz | `eframe`/`egui` | Ventana nativa con GPU, sin navegador dentro, buen soporte en Windows y rápido de iterar. |
| Buffer | `ropey` con editor propio (`forja-core` + `crates/app/src/view.rs`) desde el hito 10 | Solo se maquetan, colorean y dibujan las líneas visibles; varios cursores y plegado. Deshacer por instantáneas de la cuerda (clonarla es O(1) y comparte memoria). |
| Sintaxis | `syntect` con las gramáticas de `two-face` | Unos 200 lenguajes listos (las mismas gramáticas TextMate que usan Sublime y VS Code). Se puede añadir cualquier `.sublime-syntax`. |
| Lenguajes | LSP genérico | El soporte de lenguajes no se programa: se usan los mismos servidores que VS Code. Cualquier lenguaje con servidor LSP funciona añadiendo una línea a la configuración. |
| Agente | Cualquier proveedor con tu API key: Anthropic con su SDK oficial y el resto (OpenAI, Gemini, Mistral, OpenRouter, Ollama…) por su API compatible con la de OpenAI | Ningún modelo viene elegido de serie. Cada clave se guarda en el Administrador de credenciales de Windows. |
| Apariencia | Diseño 7 (Mezcla Fragua + Clásico) de serie; también 1 Clásico, 2 Minimal, 3 Foco y diseños propios | Todo se cambia en Ajustes › Apariencia con vista previa. Fuentes Archivo y Martian Mono (OFL, en `crates/app/fonts`) dentro del exe, o cualquiera instalada en Windows. |
| Iconos y animaciones | Phosphor (MIT, `egui-phosphor`) para la interfaz; Seti (MIT, el de VS Code, en `crates/app/fonts/seti.ttf`, tabla en `src/seti.rs`) para cada tipo de archivo con su color | Componentes propios en `src/parts.rs` con transiciones; 4 velocidades en Ajustes, «Sin animación» incluida. Solo se redibuja mientras dura una animación. |
| Git y búsqueda | El `git` del equipo; `ignore` + `regex` para buscar | Sin librería de git: hace lo mismo que la consola. La búsqueda respeta .gitignore. |

## Crates

```
forja/
├─ crates/app        ejecutable: ventana, paneles, pestañas, paleta de comandos
├─ crates/core       texto sobre ropey: dos vistas con sus cursores y pliegues, deshacer, ediciones de código (sin interfaz: se prueba solo)
├─ crates/syntax     resaltado con syntect para ~200 lenguajes, por líneas: estado del parser cada 128 líneas
├─ crates/lsp        cliente LSP genérico: un servidor por lenguaje, según configuración
├─ crates/workspace  árbol de archivos, vigilancia, búsqueda, git, detección de proyecto
├─ crates/tasks      procesos con salida por líneas y tareas (flutter, gradle, cargo, npm…)
├─ crates/agent      chat con Claude y herramientas con confirmación
└─ crates/config     ajustes en %APPDATA%\forja\ajustes.json: apariencia, diseños propios, proveedores
```

Dependencias entre crates: `app` depende de todos. `syntax`, `lsp` y `agent` dependen de `core`. Ninguno depende de `app`.

Hilos: la interfaz va en el hilo principal. LSP, procesos, red y vigilancia de archivos van en tokio y hablan con la interfaz por canales. La interfaz nunca espera a un proceso.

## Lenguajes

Se abre **cualquier archivo de texto**. Lo que cambia por lenguaje es cuánta ayuda da el editor:

| Nivel | Qué da | Lenguajes |
|---|---|---|
| Texto | Editar y guardar | Todos (hito 1) |
| Resaltado | Colores de sintaxis | ~200 con `syntect` + `two-face` (hito 2) |
| Completo | Autocompletado, errores, ir a definición, renombrar, formato | Los que tengan servidor LSP instalado (hito 3) |

Los servidores se configuran en una tabla `extensión → comando`. Hay valores de serie para los habituales (en `crates/lsp/src/lib.rs`), y cualquier otro se añade o cambia con una línea en `%APPDATA%\forja\lsp.toml`:

```toml
[lsp]
dart       = "dart language-server"          # Flutter/Dart (viene con Flutter)
java       = "jdtls"                         # Java y Gradle/Maven (Eclipse JDT LS)
kotlin     = "kotlin-lsp"
rust       = "rust-analyzer"
python     = "pyright-langserver --stdio"
typescript = "typescript-language-server --stdio"   # también JS
c          = "clangd"                        # C y C++
go         = "gopls"
csharp     = "csharp-ls"
php        = "intelephense --stdio"
# …cualquier otro servidor LSP
```

El servidor de un lenguaje solo se arranca al abrir un archivo de ese lenguaje. Si no está instalado, el archivo se abre igual con resaltado.

## Agente

- Ajustes › Modelos y API keys: añades los proveedores que quieras (tipos de serie y «Compatible con OpenAI» con URL propia). Al guardar, Forja pide su lista de modelos.
- Cada clave va al Administrador de credenciales de Windows (`forja/key/<proveedor>`). Nunca a disco en texto plano ni a los logs.
- Modelo por defecto: ninguno (se elige en el chat) salvo que lo fijes en Ajustes.
- Chat lateral en streaming con Markdown (`egui_commonmark`); el archivo abierto va como contexto si lo marcas.
- Herramientas con bucle manual: leer, listar y buscar sin preguntar; escribir archivos y ejecutar comandos siempre con permiso.

## Hitos

| # | Hito | Resultado usable |
|---|---|---|
| 1 ✅ | `app`: abrir, editar y guardar cualquier archivo de texto, pestañas, árbol de carpetas | Bloc de notas rápido |
| 2 ✅ | `syntax`: resaltado (~200 lenguajes), números de línea, Markdown con vista previa (`egui_commonmark`, sin imágenes) | Visor y editor diario |
| 3 ✅ | `lsp` genérico (probado con Dart): errores subrayados y panel de problemas, autocompletado (al escribir y Ctrl+Espacio), ir a definición (F12), formatear (Mayús+Alt+F) | Programar con ayuda en cualquier lenguaje con LSP |
| 4 ✅ | `tasks`: menú Tareas (flutter run por dispositivo, pub get, test, build apk; gradle build/clean/test/assembleDebug; cargo; scripts de npm), botones Hot reload/Hot restart/Parar, terminal PowerShell, rutas `archivo:línea` clicables | Ciclo Flutter completo |
| 5 ✅ | Raíz de proyecto por marcadores (Gradle multimódulo), un servidor por proyecto, comandos con rutas entre comillas, progreso del servidor en la barra. Probado con jdtls (Java+Gradle) y kotlin-lsp reales, instalados en `..\_lsp` | Java/Kotlin/Gradle cómodos |
| 6 ✅ | `agent`: chat en streaming (SDK oficial, TLS de Windows), API key en el Administrador de credenciales, Opus/Sonnet/Haiku, archivo abierto como contexto opcional, herramientas leer/listar/buscar (libres) y escribir/ejecutar (con permiso), caché de prompt | Sustituto del chat de VS Code |
| 7 ✅ | Paleta de comandos (Ctrl+Mayús+P), ir a archivo (Ctrl+P), búsqueda y reemplazo en el proyecto con regex (Ctrl+Mayús+F), git (cambios, diferencias, commit, push, pull, ramas; Ctrl+Mayús+G), Ajustes › Apariencia con vista previa y diseños propios, chat con varios proveedores | Pulido |
| 8 ✅ | Editor: buscar y reemplazar en el archivo (Ctrl+F, Ctrl+H, F3), ir a línea (Ctrl+G), cierre de paréntesis y comillas, sangría al pulsar Intro y Tab con la del archivo, recarga de archivos cambiados en disco (aviso si hay cambios sin guardar). Icono propio y Ajustes › Acerca de y licencias | Editor diario |
| 9 ✅ | Editor: paréntesis pareja, mover y duplicar líneas (Alt+↑/↓, Mayús+Alt+↓), Ctrl+D, editor dividido (Ctrl+Mayús+D). Lenguajes: documentación al pasar el ratón, renombrar (F2), referencias (Mayús+F12). Agente: modos de permisos (preguntar, aceptar ediciones, automático, planificación), esfuerzo, barra de contexto con resumir, edición por trozos, permiso con diferencias, comandos en el terminal de Forja, deshacer, «Pensando…» | Trabajo con agentes |
| 10 ✅ | Editor propio sobre ropey: varios cursores (Alt+clic, Ctrl+Alt+↑/↓, Ctrl+D, Esc), plegado por llaves o sangría (flecha en el margen, «⋯» para abrir), archivos enormes fluidos (solo se dibuja y colorea lo visible, y de las líneas de más de 2000 caracteres solo el tramo que se ve; colores en varios frames si se salta lejos). La ventana se abre donde se cerró: monitor, posición, tamaño y maximizada (`GetWindowPlacement` de Windows, en `ajustes.json`) | Editor para archivos de 100 000 líneas |
| 11 ✅ | Pruebas de estrés (31 archivos: líneas de 10 M de caracteres, HTML de 200 000 líneas, comentarios sin cerrar, Unicode difícil, codificaciones, binario): todas por debajo de 40 MB + 3× el tamaño del archivo. Codificaciones: UTF-16 (con o sin BOM) y Windows-1252 se abren y se guardan igual; UTF-8 roto y binario, en solo lectura con aviso y «Editar igualmente». Teclado: F6/Mayús+F6 entre zonas, Ctrl+1 editor, Ctrl+0 lateral, Ctrl+Tab y Ctrl+AvPág/RePág entre pestañas, ←/→ en el árbol, Alt sola para los menús, anillo de foco visible | Uso con teclado y archivos raros |
| 12 ✅ | Aviso de binario, menús Editar/Selección/Ver/Ir/Ayuda, atrás y adelante (Alt+←/→, ratón, flechas), guía con F1; esquema e historial del archivo, bienvenida, sesión y recientes, campana de avisos; chat con conversaciones guardadas, adjuntos y controles junto a la caja; tarjetas, barra de iconos, botones de disposición y caja de búsqueda; modo restringido | Uso diario como VS Code |
| Después | Depurador (DAP), marcas de git en el margen del editor, atajos configurables | — |

## Plan del hito 12: lo que se trae de VS Code (decidido el 20-12-2026; bloques 1–5 hechos)

Estado (21-12-2026): bloques 1 a 5 hechos, probados en la ventana y con commit. Falta la entrevista y el diseño de las extensiones (bloque 6). Decisiones tomadas al hacerlo:
- Los errores ya no abren una ventana de Windows: van en rojo a los avisos y a la campana.
- Las conversaciones del chat se guardan en `%APPDATA%\forja\chats\<carpeta>-<hash FNV>\<segundos> <título>.json`; el nombre lleva el título para listarlas sin abrirlas. Al reabrir una, el agente retoma solo el texto (no las llamadas a herramientas).
- Tarjetas y barra de iconos son dos casillas de Ajustes › Apariencia › Distribución. En ajustes guardados antes de que existieran, solo las lleva el diseño 7.
- Modo restringido: solo con carpeta abierta (un archivo suelto no lo tiene). La confianza vale para la carpeta y todo lo de dentro y se guarda en `trusted`. El agente sigue leyendo; no escribe ni ejecuta. Git pull/push y la terminal no se bloquean.

Regla legal: se toman ideas de interfaz (menús, barra de iconos, esquema, navegación), que no tienen derechos de autor, pero nunca el nombre ni el logo de VS Code, sus iconos «Codicons», sus textos ni la marca «Copilot». Iconos solo de Phosphor (MIT) y textos propios. No imitar su combinación de colores y disposición hasta parecerse a VS Code: el diseño 7 es propio.

Orden de trabajo, por uso diario:

1. **Uso diario**
   - **Aviso de archivo binario en el centro.** Al abrirlo: ventana en el centro que tapa lo suficiente para molestar, sin ocupar toda la pantalla, con «No abrir» y «Abrir en solo lectura». Al pulsar «Editar igualmente»: otra igual, con «Entiendo que puedo corromperlo» y «Seguir en solo lectura». Las dos llevan «No volver a mostrar», que se vuelve a activar en Ajustes.
   - **Menús que faltan:** Editar (deshacer, rehacer, cortar, copiar, pegar…), Selección, Ver, Ir y **Ayuda**.
   - **Navegación ← →:** volver a donde estaba el cursor antes de un salto (F12, buscar, Ctrl+G), también entre archivos. Con Alt+← / Alt+→, los botones atrás/adelante del ratón y dos flechas en la barra.
   - **Ayuda con F1** (y desde el menú Ayuda): pestaña de solo lectura con una guía en Markdown de cada función, índice clicable y Ctrl+F. Solo en castellano, comprimida dentro del exe (unos 20–40 KB). Debe responder a la mayoría de las dudas.
2. **Lateral, bienvenida y avisos**
   - **Esquema del archivo:** funciones y clases sacadas del servidor LSP.
   - **Historial del archivo:** commits de git que lo tocaron, con sus diferencias.
   - **Pantalla de bienvenida:** logo de Forja de fondo, atajos dibujados como teclas, carpetas recientes y archivos recientes.
   - **Reabrir la sesión anterior:** carpeta y pestañas. Si Forja se abre con un archivo, solo se abre ese archivo, sin bienvenida ni sesión anterior.
   - **Barra lateral vacía:** dos botones, «Abrir carpeta…» (Ctrl+Mayús+O) y debajo «Abrir archivo…» (Ctrl+O).
   - **Campana de notificaciones** en la barra de estado: los avisos pasajeros y también los errores que hoy salen en una ventana de Windows. Se marca hasta que se abre.
3. **Chat**
   - **Sesiones guardadas** por carpeta, sin límite; se borran a mano y solo se carga la que se abre.
   - **Modo de permisos y modelo** junto a la caja de texto.
   - **Botón para adjuntar archivos.**
   - Descartado: dictado por voz.
4. **Aspecto**
   - **Paneles como tarjetas** (esquinas redondeadas y separación) y **barra de iconos vertical** en lugar de las pestañas del lateral. De serie en el diseño 7 y se pueden quitar en Ajustes › Apariencia; los diseños 1, 2 y 3 quedan igual.
   - **Botones de disposición** para mostrar u ocultar la barra lateral, el panel inferior y el chat.
   - **Caja de búsqueda central** en la barra, que abre la paleta.
5. **Modo restringido**
   - Al abrir una carpeta en la que aún no confías, se bloquean los **comandos y escrituras del agente** y las **tareas del proyecto** (npm, gradlew, cargo…) hasta que digas que confías.
   - Los servidores de lenguaje y la terminal no se bloquean.

6. **Extensiones** (decidido en entrevista el 21-12-2026, sin empezar):
   - **Sistema propio** para las que llevan código, y además se aceptan de las de VS Code solo los **datos**: temas de color, gramáticas y snippets (nada que se ejecute). No se ejecutan extensiones de VS Code (harían falta Node.js y su API: +150–300 MB).
   - Las de código se escriben en cualquier lenguaje que compile a **WebAssembly** y corren aisladas con `wasmi` (exe +1–2 MB; 1–5 MB de RAM por extensión cargada; sin extensiones, 0).
   - **Qué pueden tocar**: añadir órdenes a la paleta y a los menús, leer y cambiar el texto abierto y mostrar avisos. Disco, red o procesos solo si la extensión lo declara y el usuario lo aprueba al instalarla.
   - **Instalar**: botón en Ajustes › Extensiones que abre el selector de archivos para elegir la extensión (.zip, .wasm, .vsix o carpeta). Dónde se descarga es cosa del usuario. Forja la copia a `%APPDATA%\forja\extensiones` (así sigue funcionando aunque se borre o mueva el original) y desde ahí se activa o se quita.
   - Partes, de pocos minutos cada una: **6a** Ajustes › Extensiones (instalar copiando, listar, activar, quitar); **6b** abrir .zip/.vsix al instalar; **6c** temas de color de VS Code (JSON → tema del editor); **6d1** crear archivos y carpetas desde el árbol y el menú Archivo (Ctrl+N; decidido el 21-12-2026) ✅; **6d2** snippets de VS Code (en el autocompletado, con huecos que se recorren con Tab y los repetidos editados a la vez con varios cursores; sin Mayús+Tab) ✅; **6d3** gramáticas de VS Code ✅: el tmLanguage.json se convierte a sublime-syntax (JSON es YAML) y va en un SyntaxSet aparte, que se mira antes que el de serie (unirlos cargaría las ~200 de serie en memoria). Las expresiones que no compilan se saltan; los ámbitos de más de 8 partes se recortan (límite de syntect); `while` se aproxima con un cierre. Con todas las de VS Code: 74 de 75 (falla MagicPython, Forja ya trae Python). RAM: +0,2 MB por una gramática pequeña, +2,2 MB con la de JavaScript, un tema y ShaderLab; **6e–6h** ✅ extensiones con código: `forja.json` (title, wasm, commands, permissions) y un `.wasm` que exporta `memory` y `run()`; Forja le da en el módulo `forja` las funciones command, text, selection, set_text, set_selection, notify y, con permiso, read_file/write_file (dentro de la carpeta abierta), run (en la terminal de Forja, bloqueado en modo restringido) y http_get. Cada orden corre en su hilo con wasmi (`validate` y `portable-dispatch`, que no depende de llamadas en cola y no desborda la pila) y un tope de 2 000 millones de instrucciones; el resultado se aplica solo si el texto no cambió mientras tanto. Los permisos se preguntan al instalar y se cambian en Ajustes › Extensiones (`ext_perms`). Órdenes en el menú Extensiones y en la paleta. Ejemplo en `ejemplos/mayusculas`. Exe: 25 MB (+2 MB con wasmi y la red de las extensiones).

## Hito 13: lo que faltaba frente a VS Code (decidido en entrevista el 21-12-2026, hecho del 21 al 25-12-2026)

Orden (cambiado en entrevista el 21-12-2026; el prompt para hacerlo está en `PROMPT_HITO_13.md`): primero los dos fallos conocidos del hito 12, partir `main.rs` en módulos sin cambiar nada de lo que hace, y recuperar lo no guardado junto con el historial local. Después, la lista de abajo por uso diario. El panel de consumo va tras el punto 6.

1. **Editor**: comentar y descomentar con Ctrl+/ según el lenguaje; ajuste de línea (Alt+Z); Ctrl+Mayús+L (todas las coincidencias) y selección en columna (Mayús+Alt+arrastrar); guías de sangría y paréntesis de colores.
2. **Archivos y ventana**: menú contextual del árbol (renombrar, borrar a la Papelera, copiar ruta, abrir en el Explorador, nuevo archivo aquí); arrastrar archivos y carpetas a la ventana; reabrir la última pestaña cerrada (Ctrl+Mayús+T) y autoguardado opcional; visor de imágenes (.png, .jpg, .gif, .svg).
   - **Visor web** (decidido): panel al lado del código con WebView2, el motor de Edge que ya trae Windows. Abre archivos .html y el servidor local (localhost), con JavaScript, recarga al guardar y anchos de móvil, tableta y escritorio. Medido con un visor mínimo (`wry`) y una página sencilla: 8 procesos y 116 MB mientras está abierto, ninguno al cerrarlo; exe de prueba de 0,7 MB. A tener en cuenta: es una ventana nativa encima de la de egui, así que tapa los menús y avisos que caigan sobre ella; hay que ocultarla mientras se ven. Sus datos, en la carpeta de Forja.
   - **Abrir PDF** (decidido): visor lo más completo posible (páginas, zoom, buscar, seleccionar y copiar texto, índice y enlaces) con PDFium, el motor de Chrome (BSD y Apache 2.0; sus avisos van en las licencias). La DLL de 64 bits ocupa 7,5 MB: se reparte comprimida junto a Forja (unos 4 MB) y se descomprime al abrir el primer PDF, comprobando que es la esperada. Se carga solo con un PDF abierto. Medido con una versión antigua de 32 bits y un PDF de 60 páginas: 1,5 MB al abrirlo, 8,6 MB por página dibujada a 150 ppp y 3,3 MB tras pasarlas todas soltando cada una; por eso solo se guardan las visibles. Descartado: motor propio (meses para algo peor), compilar PDFium recortado y hayro (Rust; sin confirmar que saque texto). Es C++ y lee archivos ajenos: hay que actualizarlo.
3. **Sin congelarse**: búsqueda en el proyecto, reemplazar todo y git en otro hilo con progreso (hoy van en el de la ventana y en un repositorio enorme se congelaría).
4. **Ayuda de lenguaje (LSP)**: arreglos rápidos (acciones de código, Ctrl+.); ayuda de parámetros al escribir y pistas en línea (inlay hints); buscar símbolo en el proyecto (Ctrl+T) y ruta encima del editor (archivo › clase › función); resaltar las otras apariciones del símbolo.
5. **Git**: marcas en el margen (añadido, cambiado, borrado) y blame; diferencias lado a lado y resolver conflictos de merge; panel de problemas de todo el proyecto.
6. **Quejas de VS Code**: cerrar sin preguntar guardando copia de lo no guardado (hot exit; se adelanta, junto con el **historial local**: una versión en cada guardado, para volver atrás sin git); prueba automática de uso largo para fugas de memoria; terminal de verdad con el pseudoconsola de Windows (ConPTY: colores y programas interactivos).
   - **Panel de consumo** (decidido): RAM de Forja, de cada servidor de lenguaje, de cada terminal y del visor web, con botón para parar cada uno.
7. **Ajustes**: buscador en Ajustes; atajos configurables (Ajustes › Atajos); aviso discreto de versión nueva en la campana, desactivado de serie.

8. **Modo portátil (opcional)**: solo si junto a `forja.exe` hay una carpeta `portable`, los ajustes, las conversaciones y las extensiones van ahí en lugar de `%APPDATA%\forja`. Sin esa carpeta, todo sigue igual. Las API keys siguen en el Administrador de credenciales de cada equipo.

Descartado por ahora: depurador (DAP).

Recuperar lo no guardado e historial local (decidido en entrevista el 21-12-2026): historial de 30 días y 200 MB en total (al pasarse, fuera lo más viejo; se recorta al abrir Forja, en otro hilo); copia de lo no guardado 2 s después de dejar de escribir; los archivos de más de 10 MB no entran en el historial (la copia de lo no guardado se hace siempre). Almacén en `%APPDATA%\forja\copias`. La recuperación solo se hace al abrir Forja sin archivo en la orden.

Visor de imágenes (decidido en entrevista el 21-12-2026): con el crate `image` (ya iba dentro por eframe; se activan png, jpeg, gif, bmp, ico y webp: el exe pasa de 25,1 a 26,3 MB). Los `.svg`, en el visor web.

Visor web hecho (hito 13, 5c): `wry` 0.58 sin funciones por defecto (+0,3 MB de exe). Medido con una página sencilla con JavaScript: 6 procesos y 107 MB mientras está abierto; al cerrarlo, 0 procesos y Forja vuelve a su RAM. Se oculta con menús, paleta, diálogos y ventanas de egui. Los avisos de abajo a la derecha quedan detrás de él mientras está abierto (pendiente si molesta).

Visor de PDF hecho (hito 13, 5d; decidido en entrevista el 25-12-2026): PDFium 162.0.8230 de bblanchon/pdfium-binaries, comprimido con zlib **dentro del exe** (3,9 MB; se saca a `%LOCALAPPDATA%\forja` al abrir el primer PDF y se comprueba su SHA-256 cada vez). Corre en un **proceso aparte** (`forja --motor-pdf`), porque pdfium-render no descarga PDFium hasta salir: así se devuelve todo al cerrar y un PDF que lo haga fallar no tumba Forja. Exe de 26,6 a 31,7 MB. Medido con un PDF pequeño: motor de 3,9 MB, Forja +1,3 MB con las páginas visibles; al cerrar, 0 procesos. Sus licencias (PDFium y componentes) van en licencias.txt, antes de los crates. Falta: contraseñas, la versión de Linux (libpdfium.so de la misma página) y seleccionar entre páginas.

Linux (pedido el 25-12-2026): Forja debe depender lo menos posible de Windows. Lo de Windows va tras `#[cfg(windows)]` con alternativa (Papelera: `gio trash`; mostrar en carpeta: `xdg-open`; fecha de versiones en UTC). El visor web (wry) y el de imágenes ya son multiplataforma.

Terminal de verdad (decidido en entrevista el 25-12-2026): `portable-pty` (ConPTY en Windows, pty en Linux) y `vt100`; las tareas (flutter run, cargo…) también van por él. Historia: 1000 líneas con color (cada celda de vt100 ocupa 32 bytes: unos 4 MB por terminal si se llena; con 10 000 serían 38 MB). Exe de 31,7 a 32,9 MB (+1,2 MB, más de lo estimado: portable-pty trae varias dependencias). ConPTY pregunta la posición del cursor al arrancar (`ESC[6n`) y no sigue hasta que se le contesta. Falta: ratón dentro de los programas y, en Linux, matar los hijos de cada proceso.

Prueba de uso largo (hito 13, 9b): `.\prueba-larga.ps1` lanza `forja --prueba-larga 50`, que repite 50 s un ciclo (abrir 5 archivos de texto, una imagen y un PDF, escribir y deshacer, una terminal, cerrarlo todo) y mide la RAM cada 2 s; falla si el mínimo de 38–50 s supera en más de 3 MB al de 14–24 s. Primera medición (25-12-2026): 45,1 → 45,4 MB. En otra vuelta subió despacio de 46,0 a 49,3 MB y bajó a 46 al cerrar: pendiente mirarlo con una ejecución más larga. Arreglado por el camino: la lista de pestañas cerradas (Ctrl+Mayús+T) crecía sin fin; ahora guarda las 20 últimas.

Panel de consumo (hito 13, bloque 10; decidido en entrevista el 25-12-2026): código propio, sin crates: en Windows la lista de procesos (Toolhelp) y la memoria privada de cada uno (GetProcessMemoryInfo); en Linux, /proc (escrito, sin probar). Cada fila suma el proceso y sus hijos. Mide una vez por segundo y solo con la ventana abierta. Medido: Forja 38,5 MB, servidor de Dart 125 MB, terminal de PowerShell 56 MB, motor de PDF 4 MB, visor web 99 MB.

Fallos conocidos del hito 12 (encontrados al repasar el 21-12-2026; arreglados en el hito 13: `licencias.py` regenera la lista de crates y `write_file` se niega en modo restringido):
- `assets/licencias.txt` es del 19-12-2026 y no incluye `wasmi` ni sus dependencias, que ya van dentro del exe. Hay que regenerarlo antes de repartir Forja a nadie.
- `write_file` de las extensiones no mira el modo restringido: una extensión con permiso de disco escribe en una carpeta en la que aún no se confía.

Pendiente tras el hito 13:
- Visor de PDF: la versión de Linux de PDFium (contraseñas y selección entre páginas, hechas en el hito 14).
- Terminal: en Linux, matar los hijos de cada proceso (el ratón, hecho en el hito 14).
- Ajuste de línea: tabuladores y caracteres anchos cuentan como uno al partir (↑↓ por filas, hecho en el hito 14).
- Pistas en línea solo en archivos de hasta 5000 líneas.
- Paréntesis de colores: también cuentan los de cadenas y comentarios de varias líneas.
- Selección en columna (Mayús+Alt+arrastrar) y soltar archivos en la ventana: sin probar en la ventana (la herramienta de pruebas no puede hacer esos gestos).
- Aviso de versión nueva: falta el repositorio público (constante `UPDATES_REPO`).
- Uso largo: en una vuelta la RAM subió despacio de 46,0 a 49,3 MB antes de bajar; mirarlo con una ejecución más larga.
- Linux: lo de Windows va tras `#[cfg(windows)]` con alternativa, pero nada se ha compilado ni probado en Linux.
- La carpeta `..\forja-base` es un worktree de git en el commit de antes del hito 14 (b96544d), para medir la RAM uno junto al otro: se puede quitar con `git worktree remove ../forja-base`.

## Hito 14 (decidido en entrevista el 25-12-2026, hecho el 25 y 26-12-2026)

Orden, de lo más usado a diario a lo menos:

1. **↑↓ por filas y atajos del editor**: con el ajuste de línea, ↑↓ van fila a fila. Los atajos del propio editor (Ctrl+D, Ctrl+/, Alt+↑↓…) pasan a Ajustes › Atajos como los demás.
2. **Una sesión por proyecto**: cada carpeta recuerda sus pestañas, la activa y dónde estaba el cursor. Al abrir Forja sin nada, de serie la **bienvenida**; en Ajustes › General se puede cambiar a «la última carpeta».
3. **Lista de TODO y FIXME**: un icono más en la barra lateral («Pendientes»), agrupada por archivo; un clic lleva a la línea. Busca TODO, FIXME, HACK y XXX, y en Ajustes se añaden más. En otro hilo, como Buscar.
4. **Mensaje de commit escrito por la IA**: botón «Escribir el mensaje» en el panel Git; manda las diferencias de los archivos marcados al **modelo del chat** y rellena la caja (se revisa antes del commit). Lo enorme se recorta y se avisa. Sale código hacia el proveedor de IA, como en el chat.
5. **CSV como tabla**: ver y **editar celdas** (doble clic), cabecera fija, ordenar al verla; un botón cambia entre tabla y texto.
6. **Seguir un registro en vivo**: botón «Seguir» encima del editor en cualquier archivo, activado de serie en los `.log`; mientras sigue, solo lectura y baja al final. Lee solo lo nuevo (un log de 1 GB no llena la memoria).
7. **Peticiones `.http`**: «▶ Enviar» encima de cada petición (separadas con `###`); la respuesta (estado, tiempo, cabeceras y cuerpo, el JSON formateado y coloreado) en un panel a la derecha.
8. **PDF**: abrir los que tienen contraseña (se pide al abrirlos; los demás, igual que hoy; la contraseña no se guarda), **ponerla y quitarla** creando una copia nueva al lado («nombre (protegido).pdf»; el original no se toca) y seleccionar texto entre páginas.
9. **Ratón en la terminal**: los programas a pantalla completa (htop, vim, mc…) reciben clics y rueda.
10. **Visor hexadecimal** para binarios (en vez del aviso «es binario»): posición, bytes y texto; ir a una posición y buscar; abre archivos enormes sin cargarlos enteros. Se puede **editar**, con un aviso claro y cuidado de que es arriesgado; antes de guardar el primer cambio, Forja guarda el original en su carpeta de copias y dice dónde. Esa copia se puede desactivar en Ajustes, con otro aviso muy claro al desactivarla.
11. **Cuenta de GitHub**: iniciar sesión pegando un **token personal** (Forja explica dónde crearlo; se guarda en el Administrador de credenciales), «Publicar en GitHub» (crea el repositorio, añade el remoto y hace push) y clonar uno de tus repositorios de una lista. El flujo con código (github.com/login/device), más adelante.

PDF con contraseña (decidido en entrevista el 26-12-2026): PDFium abre con contraseña pero no sabe cifrar, así que poner y quitar la contraseña en una copia va con **lopdf 0.48** (MIT, sin sus funciones de serie; cifra con AES-256, «V5»), en un proceso aparte (`forja --pdf-clave`) como el motor. Descarga aprobada.

Linux: sigue «en cuenta», sin compilarlo allí.

Cómo quedó (lo que no estaba en el plan):
- Atajos del editor: tabla `keys::EDITOR` (Ctrl+D, Ctrl+Mayús+L, Ctrl+/, Alt+↑↓, Mayús+Alt+↓, Ctrl+Alt+↑↓), en Ajustes › Atajos bajo «Editor»; los menús mandan el atajo vigente. Siguen fijos los básicos (flechas, Inicio/Fin, deshacer, seleccionar todo).
- Sesión: `ajustes.json` guarda `projects` (pestañas, activa y cursor de cada carpeta, solo de las 10 recientes) y `open_last`. Al cambiar de carpeta se cierran las pestañas sin cambios de la anterior; las que tienen cambios se quedan.
- Pendientes: reutiliza la búsqueda del proyecto (respeta .gitignore, 5000 resultados como mucho).
- Mensaje de commit: una conversación aparte con el modelo del chat, en modo planificación y bloqueada (sin escribir ni ejecutar); diferencias recortadas a 40 000 caracteres.
- CSV: no guarda una copia de la tabla; cada frame lee del texto las filas que se ven. Separador adivinado (coma o punto y coma; tabulador en .tsv). Una fila por línea.
- Seguir: cada 0,5 s y solo mientras se sigue algún archivo; lee desde el último byte leído hasta el último salto de línea. Un .log de más de 16 MB se abre solo con su final, en solo lectura y sin poder guardarlo.
- .http: «▶ Enviar» al final de cada `###` y de la primera línea; sin variables ni entornos. El cuerpo de la respuesta se colorea con el tema de código del editor; como mucho 2 MB.
- PDF: el motor manda `W` cuando hace falta la contraseña y espera `clave …`; poner y quitar la contraseña va con lopdf en `forja --pdf-clave` (ver más abajo). PDFium solo se puede enlazar una vez por proceso (los tests del motor van en una sola llamada).
- Terminal: el ratón va al programa cuando lo pide (modos X10, VT200 y con movimiento; codificaciones SGR, UTF-8 y X10 hasta la columna 95); con Mayús vuelve a Forja. Probado con el vim de Git para Windows (`:set mouse=a`).
- Hexadecimal: sustituye al aviso «es binario» (que se quitó, con su «Editar igualmente» para binarios). Trozos de 64 KB, solo los que se ven. Edición sobrescribiendo bytes; guardar es síncrono (copiar el original de un archivo de GB congela unos segundos). Copia del original en `copias\originales`; `hex_no_backup` en los ajustes.
- GitHub: token en el Administrador de credenciales como `forja/key/@github`; a git le llega por `GIT_CONFIG_COUNT/KEY/VALUE` (cabecera de autorización solo para github.com), nunca en la orden ni en `.git/config`.
- Arreglado por el camino: `licencias.txt` no tenía varios crates que ya iban dentro (wry, gif, utf16string…); `medir-ram.ps1` pone `open_last` porque la sesión ya no se abre de serie.

Propuesto y no aceptado: bloquear los servidores de lenguaje en modo restringido. Siguen funcionando, aunque algunos ejecutan código del proyecto al abrirlo.

Descartado: menús dentro de la barra de título (ventana sin marco); desarrollo remoto.

Cada hito acaba con una medición de RAM (memoria privada, ventana maximizada con archivos abiertos):

| Hito | RAM privada |
|---|---|
| 1 | 34 MB |
| 2 | 44 MB |
| 3 | 35 MB (+ lo que gaste cada servidor de lenguaje: `dart` ~120 MB) |
| 6 | 36 MB |
| 7 | 39 MB (con ajustes, chat y git abiertos; exe de 19,5 MB) |
| 9 | 41 MB (editor dividido, chat con NVIDIA NIM y servidor de Dart abiertos; exe de 21 MB) |
| 12 | Sin extensiones, lo mismo que justo antes del hito, medidos uno junto al otro: ventana pequeña 34,7 (antes 34,7); maximizada en el monitor del portátil (1920×1080 al 125 %) 44,4 (antes 44,0). Con extensiones de VS Code instaladas sube lo que pesan sus datos: +3–4 MB con la de JavaScript (gramática grande y snippets), +0,2 MB con una gramática pequeña. Con el diseño 1 (fuentes de Windows) unos 41 MB en ventana pequeña. Exe de 25 MB (23 antes de las extensiones con código). En reposo, CPU a cero |
| 13 | Medido uno junto al otro con la versión de antes del hito (`medir-ram.ps1`: diseño 7, archivo pequeño, sin extensiones): ventana pequeña 38,1 (antes 38,1); maximizada 45,5 (antes 45,3). Las cifras absolutas son algo más altas que en el hito 12 porque el guion abre un `.rs` con colores en vez de un texto. Exe de 33,0 MB (25,0 antes: +3,9 PDFium comprimido, +1,2 pdfium-render, +1,2 el terminal, +1,3 formatos de imagen, +0,3 wry). Cerrados, los visores web, de PDF y de imágenes no gastan nada; abiertos, visor web ~100 MB en 6 procesos y motor de PDF ~4 MB. Prueba de uso largo: no crece (45,1 → 45,4 MB en 50 s) |
| 14 | Medido uno junto al otro con la versión de antes del hito (`medir-ram.ps1`): ventana pequeña 38,1 (antes 38,1); maximizada 45,6 (antes 45,5). Exe de 34,6 MB (33,0 antes: +1,1 lopdf y sus dependencias, el resto lo nuevo). Cerrados, los visores nuevos (CSV, hexadecimal, respuesta .http) no gastan nada; abierto, el hexadecimal guarda solo los trozos de 64 KB que se ven. Prueba de uso largo: no crece (45,2 → 38,1 MB en 50 s) |
| 15 | Medido uno junto al otro con la versión de antes del hito (`medir-ram.ps1`): ventana pequeña 38,3 (antes 38,3); maximizada 45,9 (antes 45,6). Con mirar la versión dentro del proceso subía ~1,1 MB: por eso va aparte. Prueba de uso largo: no crece (45,7 → 41,9 MB) |
| 10 | 37,5 MB con un archivo pequeño (el editor anterior, 37,7). Con uno de 100 000 líneas: 39–41 MB, se abre en menos de 1,5 s y en reposo gasta un tic de CPU cada 10 s; el anterior tardaba más de 4 s en abrirlo, gastaba 640 MB, 1,5 s de CPU cada 10 s en reposo y ~130 ms por AvPág (ahora ~35 ms, lo mismo que un frame vacío de egui en este equipo) |

Pendiente tras el hito 15:
- Sin probar: el informe con un panic de verdad, «Mandar por correo» / «Abrir aviso en GitHub», el acceso en el escritorio y la instalación en Linux (solo se compila).
- Rendimiento: el arranque depende sobre todo de eframe (ventana y OpenGL); bajar AvPág en archivos enormes con colores pediría colorear en otro hilo.
- Proyecto de cada archivo (LSP) guardado: si se crea un Cargo.toml (o similar) con el archivo abierto, no se entera hasta reabrir Forja.
- Hexadecimal: si se cierra Forja a media copia del original, la copia queda a medias (el original intacto).
- Linux: experimental, sin probar en una ventana y **sin visor web** (decidido el 26-12-2026: wry solo en Windows; en Linux necesitaría GTK y WebKit, y «Visor web» avisa de que no está). Firmar el exe, el depurador y el «modo guion», más adelante.

Pendiente tras el hito 14 (lo que sigue abierto):
- GitHub: probado solo hasta rechazar un token falso; falta probar con un token de verdad publicar y clonar. El inicio de sesión con código (github.com/login/device), más adelante.
- Mensaje de commit con la IA: probado el botón y su aviso, no la llamada al modelo (gasta la cuenta del usuario).
- .http: sin variables ni entornos.
- Terminal: el ratón en modo X10 solo hasta la columna 95.
- Atajos: los básicos del editor (flechas, Inicio/Fin, deshacer, seleccionar todo) siguen fijos.
- Hexadecimal: solo sobrescribe bytes, sin insertar ni borrar.
- Lo de antes que sigue: pistas en línea hasta 5000 líneas, paréntesis de colores en cadenas, gestos sin probar (selección en columna, soltar archivos).

## Hito 15: fallos, rendimiento y facilidad de uso (decidido en entrevista el 26-12-2026, hecho el 26-12-2026; v0.15.0)

1. **Instalarse en una carpeta fija**: si el exe se abre fuera de `%LOCALAPPDATA%\Programs\Forja`, pregunta una vez «¿Instalar Forja en este equipo?» (sí / ahora no / no volver a preguntar); también desde Ajustes. Crea acceso en Inicio y, con casilla, en el escritorio; se apunta en «Abrir con»; sale en Configuración › Aplicaciones para desinstalarlo (borra exe, accesos y «Abrir con», y pregunta si borrar también los ajustes). Sin administrador.
2. **Actualizarse desde Forja**: mirar si hay versión nueva pasa a estar activado de serie (una consulta a GitHub al abrir; se quita en Ajustes › General). Aviso en la campana con «Actualizar»: descarga en segundo plano, comprueba la huella SHA-256 de GitHub y pregunta «¿Reiniciar ahora?» (vuelven pestañas y lo no guardado); si no, se cambia al cerrar Forja.
3. **Guía de la primera vez** (se puede saltar): claro u oscuro y diseño; instalar en el equipo (si no lo está); añadir una IA (opcional); abrir una carpeta y dónde están F1 y la paleta.
4. **Barra de título oscura** cuando Forja está en oscuro (la pinta Windows según su propio modo; se le pide que siga el de Forja). Solo Windows.
5. **Informe al cerrarse de golpe**: se guarda qué falló y dónde en el código, versión y Windows (nunca contenido de archivos ni claves; la carpeta personal se cambia por «~»). Al volver a abrir, se enseña y se elige: «Mandar por correo» (a pepelacor847@gmail.com), «Abrir aviso en GitHub» (formulario rellenado) o «No mandar».
6. **Mensajes de error claros**: frase normal y entendible; un botón «Ver detalles» muestra la información técnica completa.
7. **Arranque seguro**: si dos arranques seguidos no terminan, el siguiente abre sin extensiones ni pestañas de la sesión, lo explica y ofrece volver a lo normal.
8. **Rendimiento**: medir el arranque (hasta ver la ventana y hasta poder escribir), el tiempo de cada frame y los archivos grandes; el objetivo se decide con las cifras delante. La medición entra en los guiones.
9. **Lo pendiente con límite**: guardar el hexadecimal sin congelar la ventana; «Seguir» sin llenar el deshacer; tabuladores y caracteres anchos con el ajuste de línea; celdas de CSV con saltos de línea.
10. **Menos ruido en pantalla**: «Seguir» encima del editor solo en .log y .txt (para los demás, en Ver › Seguir el archivo). Repaso del resto de la interfaz y propuesta de lista antes de cambiar nada.
11. **Linux**: compilación y tests en GitHub Actions hasta que pasen (sin probar en una ventana de Linux). El README dirá que la versión de Linux es experimental y sin garantías, que en Windows sí está probado y que Forja se ofrece tal cual, sin garantías.

Precisiones (misma entrevista):
- El informe al cerrarse de golpe recoge solo los errores de Forja (panics de Rust); los cierres nativos (controlador gráfico, visor web) quedan sin informe y sin volcados de memoria.
- «Actualizar» cambia el exe donde esté (instalado, suelto o portátil); si la carpeta no deja escribir, ofrece instalar. Nunca toca la configuración del usuario: los ajustes viven en `%APPDATA%\forja` o en `portable`, fuera del exe, y debe quedar probado.
- Mirar si hay versión nueva activado de serie también para quien ya tiene `ajustes.json` con `check_updates: false` guardado (es el valor que se guardaba antes de que existiera la opción): hace falta un campo nuevo o una migración.
- Al acabar, la sesión publica la v0.15.0 en GitHub (push, compilación automática en verde en Windows y Linux, versión con `forja.exe` hecha con gh, README y CHANGELOG al día).
- Las pruebas en la ventana siguen como hasta ahora (pantalla completa, lo más corto posible). Se contempló un «modo guion» (`forja --guion pasos.txt` que ejecuta clics, teclas y capturas por dentro sin tocar el ratón del usuario) y se dejó para más adelante.

Decidido durante el hito (26-12-2026):
- Rendimiento: como máximo, **no empeorar** (`medir-rendimiento.ps1` marca en rojo lo que pase de: ventana 300 ms; poder escribir 500 ms con un archivo pequeño y 700 ms con uno grande; frame p95 5 ms en uno pequeño o en un texto de 20 MB, 50 ms bajando por un .rs de 100 000 líneas). Como objetivo, **bajar en todo**: lista de lo que más probablemente ahorra a lo que menos, y pruebas por lotes.
- Menos ruido: fuera «sin servidor de lenguaje para este archivo»; si falta el servidor, «Sin rust-analyzer» y la explicación al pasar el ratón; la ruta bajo las pestañas solo si el archivo está en una subcarpeta (o hay símbolos que enseñar).
- `graphify-out/` (grafo del código hecho con graphify, solo análisis local) queda fuera de git.

Cómo quedó (lo que no estaba en el plan):
- Rendimiento: lo que más costaba era `project_root` del cliente LSP (decenas de comprobaciones en el disco, varias veces por frame en cualquier archivo con lenguaje): ahora se guarda por archivo y carpeta abierta. Frame con un .rs pequeño, de ~50 ms a ~1 ms. Abrir archivos grandes: sin copiar el texto, los caracteres de control se cuentan por bytes y los `\r\n` se quitan en el sitio. `--medir <s> <salida>` (medir.rs) y `medir-rendimiento.ps1` (tres veces cada caso, la mejor; límites en rojo). Cifras al acabar (portátil, la mejor de 3): ventana 120 ms y escribir 215 ms con un .rs pequeño (frame 0,7 ms); .rs de 100 000 líneas, ventana 192, escribir 298, frame medio 14 ms bajando 40 líneas por frame (colorear 9,5); texto de 20 MB, ventana 246, escribir 346, frame 1,4 ms. Lo que queda es de eframe (crear la ventana y OpenGL, ~100–190 ms) y de maquetar y colorear las líneas nuevas.
- Mirar la versión nueva va en un proceso aparte (`forja --mirar-version`): HTTPS dentro de Forja dejaba ~1,1 MB de RAM para siempre.
- Errores: `Toasts::fail(qué, error)` y `parts::error_label` traducen los códigos de sistema más comunes (no existe, sin permiso, abierto por otro, disco lleno, ya existe, red); el resto, frase sin causa y «Ver detalles».
- Informe de cierre: hook de panic solo en el hilo de la ventana; quita de lo que va entre comillas invertidas lo largo o con espacios (trozos de texto) y cambia la carpeta personal por «~»; Windows y su compilación salen del registro. Arranque seguro: `arranques-sin-acabar` en la carpeta de datos; en modo seguro la sesión ni se abre ni se guarda al cerrar.
- Instalar: `install.rs`; accesos directos con WScript.Shell desde PowerShell (sin más dependencias); `FORJA_NOMBRE` cambia el nombre para probar sin tocar la instalación de verdad; «Abrir con» va por el nombre del exe. Los reinicios (instalar, actualizar, volver a lo normal) salen del Job Object (`JOB_OBJECT_LIMIT_BREAKAWAY_OK` + `CREATE_BREAKAWAY_FROM_JOB`); antes morían con la Forja que los abría.
- Actualizar: `update.rs`; huella del campo `digest` de la API de GitHub; el exe en marcha se renombra a `.viejo` y se borra al abrir la siguiente vez. `no_updates` sustituye a `check_updates` (que ya no se lee).
- Guía de la primera vez: sale si no había `ajustes.json`; instala sin reiniciar.
- Ajuste de línea: el ancho de cada carácter se mide con la fuente (un carácter sin glifo sale como un cuadro de una columna).
- `graphify-out/` (grafo del código, solo análisis local) fuera de git.
- Probado en la ventana: barra oscura, «Seguir» y Ver › Seguir el archivo, ajuste con tabuladores y anchos, CSV con saltos de línea, «Ver detalles», informe de cierre, arranque seguro y «Volver a lo normal», guía, instalar y desinstalar (con el nombre ForjaPrueba). Sin probar: el hook con un panic de verdad, «Mandar por correo» y «Abrir aviso en GitHub» (abren el navegador o el correo), «Abrir carpeta…» de la guía y el acceso en el escritorio.

Descartado por ahora: **firmar forja.exe** (certificado 200-400 €/año, o Trusted Signing ~10 $/mes si admite particulares en España; SignPath gratis no vale porque PolyForm no es una licencia de código abierto aprobada). El README explicará el aviso de SmartScreen.

No se publican en el repositorio nuestras reglas internas de trabajo (se quitaron de CONTRIBUTING).

## Publicación en GitHub (decidido en entrevista el 26-12-2026)

- Repositorio **público** `forja` en la cuenta Blocklight-1; el aviso de versión nueva mira ahí (`UPDATES_REPO`).
- Se sube el código, ARQUITECTURA.md (sin rutas del equipo), los guiones de prueba y medición, las extensiones de ejemplo con sus .wasm, README «bonito» con capturas, CONTRIBUTING con plantillas para avisar de fallos, CHANGELOG por hitos y compilación automática (GitHub Actions, Windows). El exe va en Releases.
- No se suben los PROMPT_HITO_*.md ni CLAUDE.md: se borran de toda la historia (que se sube completa, con sus commits) y quedan en `.gitignore`. Antes, rama de respaldo `respaldo-antes-de-publicar` con la historia original.
- Licencia **PolyForm Noncommercial 1.0.0**: uso y cambios libres, no comercial. No obliga a que los cambios sigan con la misma licencia (se aceptó así; CC BY-NC-SA sí lo hacía, pero no es para software). CONTRIBUTING lleva una cláusula para que el autor pueda licenciar las aportaciones también con otras condiciones (por ejemplo, una licencia comercial).
- Fallos: al correo pepelacor847@gmail.com o con el formulario de GitHub.

## Notas

- **Cuenta de GitHub (contemplado el 21-12-2026; hecha en el hito 14 con token personal).** Subir cambios (push) a GitHub ya funciona sin nada nuevo: Git para Windows trae Git Credential Manager, que pide el inicio de sesión en el navegador la primera vez y guarda el permiso en el Administrador de credenciales. Lo que falta es lo que necesita la API de GitHub: **crear el repositorio en GitHub** desde Forja («Publicar en GitHub»: crea el repo, añade el remoto y hace push) y **clonar uno de tus repos** de una lista. Cómo: iniciar sesión con el flujo de dispositivo de GitHub (Forja enseña un código, se escribe en github.com/login/device y GitHub da un token), guardado en el Administrador de credenciales como las API keys; para ese flujo hace falta registrar una «OAuth App» de Forja en GitHub (gratis, la registra el usuario una vez) o, más simple, pegar un token personal. Coste: unas 200–300 líneas, 0 MB de RAM y 0 MB de exe (reqwest y el Administrador de credenciales ya están dentro). Conclusión: merece la pena si se quiere publicar o clonar sin salir de Forja; si solo se suben cambios a repos que ya existen, no hace falta nada.

- Cada crate añade sus dependencias con `cargo add` al llegar a su hito; los crates vacíos son la estructura prevista.
- Se compila con `compilar.ps1` (cargo del PATH, o un Rust guardado en `..\_rust`).
