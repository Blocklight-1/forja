# Guía de Forja

Forja es un editor de código ligero: abre cualquier archivo de texto, colorea unos 200 lenguajes, usa los mismos servidores de lenguaje que otros editores para autocompletar y señalar errores, lanza tareas y terminales y tiene un chat con el modelo de IA que elijas.

Esta guía está en la columna de la derecha; a la izquierda tienes el índice. Pulsa **Ctrl+F** para buscar una palabra en toda la guía: Intro salta a la siguiente coincidencia y Mayús+Intro a la anterior. **Esc** cierra la búsqueda y **Ctrl+W** cierra la guía.

## Primeros pasos

- **Abrir una carpeta**: Archivo › Abrir carpeta (`Ctrl+Mayús+O`). La carpeta aparece en el lateral izquierdo como un árbol y es la raíz del proyecto: búsqueda, git, tareas y chat trabajan dentro de ella.
- **Abrir un archivo suelto**: Archivo › Abrir archivo (`Ctrl+O`).
- **Ir a un archivo del proyecto por su nombre**: `Ctrl+P` y escribe parte del nombre o de la ruta; no hace falta escribirlo seguido (`mnrs` encuentra `main.rs`).
- **Ver todas las órdenes**: `Ctrl+Mayús+P` abre la paleta de comandos. Escribe palabras sueltas: «git push», «terminal», «ajustes».
- También puedes abrir un archivo o una carpeta arrastrándolo al icono de Forja o con `forja.exe ruta` desde la consola.

## Bienvenida y sesión

- Sin pestañas abiertas, el centro muestra la **bienvenida**: abrir carpeta o archivo, la guía, las carpetas y archivos recientes (un clic los abre) y los atajos principales.
- **Cada carpeta recuerda su sesión**: sus pestañas, la activa y dónde estaba el cursor en cada una. Al abrir otra carpeta, las pestañas de la anterior se guardan y se cierran (las que tienen cambios sin guardar se quedan abiertas) y vuelven las de la nueva. Se recuerdan las de las 10 carpetas recientes.
- Al abrir Forja **sin nada más** sale la bienvenida; en Ajustes › General se puede cambiar a «la última carpeta, con sus pestañas».
- Si abres Forja con un archivo (doble clic en él, «Abrir con», o `forja.exe archivo`), se abre solo ese archivo. Con una carpeta, esa carpeta con sus pestañas.
- Con el lateral vacío (sin carpeta), sus dos botones abren una carpeta (`Ctrl+Mayús+O`) o un archivo (`Ctrl+O`).

## Avisos y la campana

- Los avisos breves («Guardado», «Renombrado»…) aparecen abajo a la derecha y se desvanecen. Los **errores** salen en rojo y duran más.
- Todo queda en la **campana** de la esquina derecha de la barra de estado. Si hay avisos sin mirar, la campana cambia de icono y de color hasta que la abres. **Borrar todos** vacía la lista; Esc o un clic fuera la cierran.

## Pestañas y archivos

- **Crear un archivo**: `Ctrl+N`, Archivo › Nuevo archivo… o el botón de la hoja con + en la cabecera del árbol. Escribe el nombre e Intro: se crea junto al archivo activo (o en la carpeta abierta) y se abre. Puede llevar carpetas: `src/nuevo.rs` crea también `src`.
- **Crear una carpeta**: Archivo › Nueva carpeta… o el botón de la carpeta con + del árbol.
- No se puede crear nada fuera de la carpeta abierta ni sobrescribir algo que ya existe: la caja dice por qué.
- **Clic derecho en el árbol**: nuevo archivo o carpeta ahí mismo, renombrar (también vale escribir `otra/carpeta/nombre` para moverlo), mandar a la Papelera (pregunta antes y se recupera desde la Papelera de Windows), copiar la ruta entera o la relativa a la carpeta abierta y mostrarlo en su carpeta (el Explorador en Windows). Las pestañas de lo renombrado siguen abiertas con su nombre nuevo.
- **Arrastrar a la ventana**: suelta archivos sobre Forja para abrirlos, o una carpeta para abrirla como proyecto.

- Cada archivo abierto es una pestaña arriba del editor. Un punto en la pestaña indica cambios sin guardar.
- `Ctrl+S` guarda. `Ctrl+W` cierra la pestaña; si tiene cambios sin guardar, Forja pregunta antes.
- `Ctrl+Mayús+T` (o Archivo › Reabrir la pestaña cerrada) vuelve a abrir la última pestaña cerrada; pulsándolo más veces, las anteriores.
- **Guardar automáticamente** (Archivo › Guardar automáticamente, desactivado de serie): guarda cada archivo un segundo después de dejar de escribir.
- `Ctrl+Tab` y `Ctrl+AvPág` pasan a la pestaña siguiente; `Ctrl+Mayús+Tab` y `Ctrl+RePág`, a la anterior.
- El botón central del ratón sobre una pestaña la cierra.
- Al cerrar la ventana, Forja **no pregunta**: guarda aparte una copia de lo que no has guardado y, la próxima vez que la abras sin nada más, vuelve a ponerlo en su pestaña (con el punto de cambios sin guardar). También se copia solo 2 segundos después de dejar de escribir, así que tras un apagón o un cierre de golpe se recupera casi todo. Los archivos siguen sin tocar hasta que guardas.
- Si un archivo abierto cambia en disco (otro programa, git, el agente) y aquí no lo has tocado, se recarga solo. Si lo has tocado, aparece un aviso arriba del editor con dos opciones: **Recargar del disco** (pierdes lo de aquí) o **Mantener los míos** (al guardar sobrescribes el disco).

## Imágenes

- Los `.png`, `.jpg`, `.gif` (su primer fotograma), `.bmp`, `.ico` y `.webp` se abren en un visor en vez de en el editor: arriba, su tamaño en píxeles y lo que ocupa; los cuadros grises de detrás son lo transparente.
- **Ajustar** hace que quepa entera; **100 %** la muestra a tamaño real. `Ctrl+rueda` acerca y aleja.
- Forja no edita imágenes: `Ctrl+S` sobre una no hace nada. Al cerrar la pestaña se libera toda su memoria.

## PDF

- Los `.pdf` se abren en un visor: las páginas seguidas, de arriba abajo. Arriba, la página en la que estás, el zoom (lupas, `Ctrl+rueda`; el porcentaje vuelve al ancho del panel) y una caja para **buscar**: se marcan todas las apariciones e Intro o las flechas van de una a otra.
- **Seleccionar y copiar**: arrastra sobre el texto y `Ctrl+C`. La selección puede seguir por las páginas siguientes o anteriores.
- **Índice**: el botón de la lista (si el PDF tiene índice) lo muestra a la izquierda; un clic lleva a esa parte.
- **Enlaces**: un clic en un enlace lleva a su página o abre la dirección en el navegador.
- Lo dibuja PDFium (el motor de PDF de Chrome) en un proceso aparte que solo existe mientras hay un PDF abierto: al cerrar la pestaña se devuelve toda la memoria, y un PDF roto no puede cerrar Forja. Solo se guardan las páginas que se ven.
- **Contraseñas**: si el PDF tiene contraseña, Forja la pide al abrirlo (no se guarda: al cerrar la pestaña se olvida). El candado de la barra crea una **copia** al lado con contraseña («nombre (protegido).pdf», cifrado AES-256) o, si se abrió con ella, sin contraseña («nombre (sin contraseña).pdf»). El original no se toca. Esto lo hace lopdf, también en un proceso aparte.

## CSV como tabla

- Los `.csv` y `.tsv` se abren como **tabla**: la cabecera queda fija arriba y el número de línea a la izquierda. El separador se adivina (coma o punto y coma; tabulador en `.tsv`).
- **Doble clic** en una celda para cambiarla; `Intro` o hacer clic fuera la apunta, `Esc` la deja como estaba. Queda sin guardar como cualquier cambio (`Ctrl+S`, `Ctrl+Z`).
- Un clic en la cabecera **ordena la vista** por esa columna (números como números); otro, al revés; un tercero, como en el archivo. El archivo no cambia de orden.
- **Ver como texto** / **Ver como tabla** cambia entre los dos modos. Límite: una fila por línea (una celda con saltos de línea dentro se ve partida).

## Seguir un registro

- El botón **Seguir**, encima del editor en los `.log` y `.txt` (en los demás, **Ver › Seguir el archivo**), va leyendo lo que se añade al final del archivo (cada medio segundo) y baja hasta ahí. Mientras sigue, el archivo está en solo lectura; otro clic lo para.
- Los `.log` se abren ya siguiéndose. Solo se lee lo nuevo, nunca el archivo entero otra vez; si se vacía o rota, se vuelve a leer desde el principio.
- Un `.log` de más de 16 MB se abre solo con su final (los últimos 16 MB), en solo lectura y sin poder guardarlo, para no llenar la memoria.

## Peticiones .http

- En un archivo `.http` (o `.rest`) cada petición va separada de la siguiente con una línea `###`. Una petición es la línea `MÉTODO url` (o solo la url, que es un GET), sus cabeceras (`Nombre: valor`) y, tras una línea en blanco, el cuerpo. Las líneas que empiezan por `#` o `//` son comentarios.
- **▶ Enviar**, al final de cada `###` y de la primera línea, manda la petición de debajo (en otro hilo; espera como mucho 30 s).
- La respuesta sale en un panel a la derecha: estado, tiempo, cabeceras y cuerpo (el JSON, formateado), coloreado con el tema de código del editor. Se puede seleccionar y copiar. Al cerrar el panel se suelta la respuesta.
- Aún no hay variables (`@nombre = valor`) ni entornos.

## Visor web

- Ver › Visor web (o la paleta) abre un panel a la derecha con una página de verdad (WebView2, el motor de Edge que trae Windows): el `.html` activo, o lo que escribas en su caja de dirección (`localhost:3000`, una dirección de internet o la ruta de un archivo).
- Con un `.html` o `.svg` en el árbol, clic derecho › Abrir en el visor web. Los `.svg` se abren a la vez en el visor (para verlos) y en una pestaña (para editarlos).
- Se **recarga solo al guardar**; el botón de flechas recarga a mano. Los botones de pantalla, tableta y móvil cambian el ancho de la página (todo el panel, 768 y 375 píxeles).
- Mientras hay un menú, la paleta u otra ventana abierta, la página se oculta un momento: es una ventana aparte y si no los taparía.
- Cerrado no gasta nada; abierto, lo que gaste la página (unos 100 MB con una sencilla). Se ve en el panel de consumo. Sus datos (galletas, caché) van en `%APPDATA%\forja\visor-web`.

## Codificaciones y archivos raros

- Forja detecta y conserva la codificación: UTF-8 (con o sin BOM), UTF-16 y Windows-1252. Los saltos de línea de Windows (CRLF) también se conservan al guardar.
- Un archivo **UTF-8 con bytes rotos** se abre en solo lectura: los bytes que no se entienden se ven como �, y al guardar se perderían. Si aun así quieres editarlo, pulsa **Editar igualmente** en el aviso de arriba.
- Un **archivo binario** (un .exe, un .zip, un .dat…) no es texto: se abre en el **visor hexadecimal**. Cada fila, su posición, 16 bytes en hexadecimal y los mismos como texto (`·` donde no son letras). Lee del disco solo lo que se ve, así que abre archivos de varios GB.
- **Ir a** una posición (`0x1F00`, `1F00h` o `7936`) e **Intro**. **Buscar** texto o bytes (`FF 00 1A` o `0xCAFE`) e **Intro**: busca desde el byte marcado y da la vuelta al llegar al final.
- **Editar** (tras un aviso, porque es arriesgado): un clic en un byte lo marca; escribe dos cifras hexadecimales para cambiarlo y pasa al siguiente. Las flechas y AvPág/RePág mueven la marca. Los cambiados salen en otro color. Solo se sobrescriben bytes: no se insertan ni se borran.
- `Ctrl+S` escribe los cambios en el propio archivo. Antes de guardar el primero, Forja copia el original en `%APPDATA%\forja\copias\originales` y dice dónde. Esa copia se puede quitar en Ajustes › General (con otro aviso: sin ella no hay vuelta atrás).
- Los dos avisos tienen la casilla **No volver a mostrar**. Para que vuelvan a salir: Ajustes › General.

## Escribir y editar

- **Deshacer** `Ctrl+Z`, **rehacer** `Ctrl+Y` o `Ctrl+Mayús+Z`. También están en el menú Editar.
- **Cortar, copiar y pegar**: `Ctrl+X`, `Ctrl+C`, `Ctrl+V`. Sin nada seleccionado no copian nada.
- **Sangría**: Intro mantiene la sangría de la línea y la aumenta tras `{`, `(` o `[`; si el cierre estaba justo detrás, lo baja a su propia línea. Tab mete un nivel con lo que use el archivo (espacios o tabuladores) y Mayús+Tab lo quita. Con varias líneas seleccionadas, Tab y Mayús+Tab las mueven todas.
- **Paréntesis y comillas**: al escribir `(`, `[`, `{` o comillas se cierran solos; si escribes el de cierre y ya estaba, se lo salta. No se cierran si hay texto pegado detrás del cursor.
- **Pareja de paréntesis**: con el cursor junto a uno, su pareja se marca con un recuadro. Los paréntesis, corchetes y llaves van de colores según lo anidados que están (tres colores que se repiten), salvo los que van dentro de una cadena o un comentario de una sola línea.
- **Comentar**: `Ctrl+/` (en el teclado español, `Ctrl+Mayús+7`) comenta las líneas del cursor o de la selección con el comentario de su lenguaje (`//`, `#`, `--`, `<!-- -->`…); si ya lo estaban todas, las descomenta.
- **Guías de sangría**: una raya fina por cada nivel de sangría ayuda a ver dónde empieza y acaba cada bloque.
- **Ajuste de línea**: `Alt+Z` (o Ver › Ajustar las líneas largas) hace que las líneas que no caben sigan debajo en vez de salirse por la derecha. Se recuerda al cerrar. Las flechas ↑↓ (y AvPág, RePág) van fila a fila, como se ven.
- **Mover líneas**: `Alt+↑` y `Alt+↓`. **Duplicar**: `Mayús+Alt+↓`.
- **Borrar palabras**: `Ctrl+Retroceso` y `Ctrl+Supr`.
- **Moverse**: `Ctrl+←/→` salta palabras, `Inicio` va al principio del texto de la línea (otra vez, al principio de la línea), `Ctrl+Inicio/Fin` al principio o final del archivo.
- **Teclados con tildes y asiáticos**: la composición se ve encima del cursor y entra al confirmarla.

## Selección y varios cursores

- **Seleccionar todo**: `Ctrl+A`. Doble clic selecciona una palabra; triple clic, la línea; un clic en el número de línea, también la línea.
- **Mayús+clic** extiende la selección hasta donde pinchas.
- **Añadir un cursor**: `Alt+clic` donde quieras, o `Ctrl+Alt+↑/↓` para poner uno en la línea de arriba o abajo.
- **Siguiente coincidencia**: `Ctrl+D` selecciona la palabra del cursor y, cada vez que lo pulsas, añade un cursor en la siguiente aparición. Así se cambian varias a la vez.
- **Todas las coincidencias**: `Ctrl+Mayús+L` pone un cursor en cada aparición de la selección (o de la palabra del cursor) en el archivo.
- **Selección en columna**: `Mayús+Alt` y arrastrar con el ratón selecciona un rectángulo: un cursor por línea, en las mismas columnas.
- **Volver a un solo cursor**: `Esc`.
- Todo esto también está en el menú Selección.

## Plegar código

- Pasa el ratón por el margen: aparece una flecha junto a las líneas que abren un bloque (por llaves o por sangría). Un clic pliega el bloque y deja `⋯` al final de la línea.
- Un clic en `⋯` o en la flecha lo despliega. Si el cursor entra en un bloque plegado, se abre solo.

## Buscar y reemplazar

- **En el archivo**: `Ctrl+F` abre la barra de búsqueda arriba del editor. Intro va a la siguiente coincidencia, Mayús+Intro a la anterior; `F3` y `Mayús+F3` también. Todas las coincidencias se marcan en el texto y la actual con un borde.
- Botones de la barra: **Aa** distingue mayúsculas, **Palabra** solo palabras enteras, **.\*** expresión regular.
- **Reemplazar**: `Ctrl+H`. «Reemplazar» cambia la actual y pasa a la siguiente; «Reemplazar todo» las cambia todas de una vez (se deshace con `Ctrl+Z`). Con expresión regular, `$1` en el reemplazo es el primer grupo.
- **En el proyecto**: `Ctrl+Mayús+F` abre la búsqueda en el lateral. Respeta el .gitignore. Un clic en un resultado abre el archivo en esa línea.
- **Reemplazar en el proyecto**: escribe el texto nuevo y pulsa «Reemplazar todo». Pide confirmación porque escribe en disco y no se puede deshacer; si algún archivo afectado tiene cambios sin guardar, avisa para que lo guardes antes.
- Buscar, reemplazar todo, la lista de «Ir a archivo» y git trabajan **en otro hilo**: la ventana sigue respondiendo en un proyecto enorme. Mientras, se ve una barra con lo que lleva (archivos hechos de cuántos) y un botón **Cancelar**: buscar se queda con lo encontrado hasta ese momento y reemplazar deja hechos los archivos que ya había tocado. Git no se puede parar a medias: cancelarlo es dejar de esperarlo.

## Moverse por el código

- **Ir a línea**: `Ctrl+G` y escribe el número; `120:8` va a la línea 120, columna 8.
- **Ir a definición**: `F12` sobre un nombre (necesita servidor de lenguaje).
- **Referencias**: `Mayús+F12` lista en el lateral todos los sitios donde se usa el símbolo.
- **Atrás y adelante**: `Alt+←` vuelve a donde estaba el cursor antes del último salto (F12, una búsqueda, Ctrl+G, abrir otro archivo o cambiar de pestaña) y `Alt+→` deshace esa vuelta. Funcionan entre archivos, con los botones laterales del ratón (atrás y adelante) y con las dos flechas de la barra de menús.
- **Saltar entre zonas**: `F6` y `Mayús+F6` pasan el teclado por el lateral, el editor, el chat y la terminal. `Ctrl+1` vuelve al editor y `Ctrl+0` va al lateral.

## Editor dividido

- `Ctrl+Mayús+D` (o `Ctrl+\`) divide el editor en dos: a la izquierda el archivo activo y a la derecha el mismo u otro, que se elige en la lista de arriba.
- Con el mismo archivo a los dos lados, cada mitad tiene su cursor y sus pliegues, y lo que escribes en una se ve en la otra.
- La X de la derecha o el mismo atajo cierran la división.

## Markdown

- En un archivo `.md` aparece el botón **Vista previa** arriba del editor: muestra el texto formateado al lado mientras escribes.
- La vista previa no carga imágenes. En archivos de más de 1 MB o con tablas o listas de más de 2000 líneas seguidas no se muestra, para no llenar la memoria.

## Archivos enormes

- Forja solo maqueta y colorea lo que se ve, así que abre archivos de cientos de miles de líneas con soltura.
- De las líneas de más de 2000 caracteres solo se maqueta el tramo visible. En esas líneas, si hay tabuladores o caracteres anchos antes de lo que se ve, el cursor puede quedar ligeramente desplazado.
- Al saltar muy lejos en un archivo grande, los colores pueden tardar un instante en aparecer.

## Lenguajes y servidores LSP

Forja colorea unos 200 lenguajes sin instalar nada. Para autocompletar, ver errores, ir a definición, renombrar y formatear usa un **servidor de lenguaje** (LSP), el mismo que usan otros editores.

- Si el servidor del lenguaje está instalado y en el PATH, se arranca solo al abrir un archivo de ese lenguaje. Si no está, el archivo se abre igual, solo con colores. La barra de estado dice qué servidor está activo o que no hay ninguno.
- Vienen configurados: Dart, Java (jdtls), Kotlin, Rust (rust-analyzer), Python (pyright), TypeScript y JavaScript, C y C++ (clangd), Go (gopls), C# y PHP.
- **Añadir o cambiar uno**: crea o edita `%APPDATA%\forja\lsp.toml`:

```toml
[lsp]
rust = "rust-analyzer"
python = "pyright-langserver --stdio"
```

- **Autocompletar**: aparece al escribir tras un punto o al empezar una palabra; también con `Ctrl+Espacio`. Flechas para elegir, Intro o Tab para aceptar, Esc para cerrar.
- **Errores**: se subrayan en rojo (errores), amarillo (avisos) o azul (información). Pasa el ratón para leer el mensaje. La barra de estado cuenta errores y avisos; un clic ahí abre la lista y un clic en un error lleva a su línea.
- **Documentación**: deja el ratón medio segundo sobre un nombre.
- **Renombrar**: `F2` sobre un nombre, escribe el nuevo e Intro. Cambia todos los archivos del proyecto donde aparece.
- **Formatear**: `Mayús+Alt+F`.
- En proyectos Gradle o Maven con varios módulos, Forja busca la raíz del proyecto por sus archivos (settings.gradle, pom.xml…) y arranca un solo servidor para todo.

### Más ayuda del servidor de lenguaje

- **Arreglos rápidos**: `Ctrl+.` (o Código › Arreglos rápidos) sobre un error o un trozo de código abre la lista de lo que el servidor sabe arreglar o reorganizar (quitar un import sin usar, añadir el que falta, extraer una función…). Se elige con ↑↓ e Intro o con un clic; `Esc` la cierra.
- **Ayuda de parámetros**: al escribir `(` o `,` en una llamada aparece encima la firma de la función, con el parámetro en el que estás subrayado. Se quita al cerrar el paréntesis, al cambiar de línea o con `Esc`.
- **Pistas en línea**: en gris y más pequeñas, dentro del código, lo que el servidor deduce: tipos de variables y nombres de parámetros. Solo están para leer; al escribir se quitan un momento y vuelven al parar (en archivos de hasta 5000 líneas).
- **Símbolos del proyecto**: `Ctrl+T` busca clases, funciones… en todo el proyecto (primero lo que empieza por lo escrito y lo tuyo antes que lo de las bibliotecas). Intro lleva a él.
- **Ruta encima del editor**: archivo › clase › función en la que está el cursor; un clic en cada parte lleva a ella.
- **Otras apariciones**: con el cursor quieto sobre un nombre, se marcan sus otros usos en el archivo.

## Terminal y tareas

- `Ctrl+J` muestra u oculta el panel de abajo. Si no hay ninguna terminal, abre una de PowerShell. El `+` abre otra.
- Es una **terminal de verdad** (ConPTY en Windows): haz clic en ella y escribe. Funcionan los colores, la historia con ↑↓, el autocompletado con Tab y los programas a pantalla completa (el paginador de `git log`, vim, htop…). `Ctrl+C` interrumpe; con texto seleccionado (arrastrando), lo copia. `Ctrl+V` pega. La rueda del ratón sube por la historia (las últimas 1000 líneas); al escribir vuelve abajo. Si el programa pide el ratón (htop, vim con `:set mouse=a`, mc…), los clics, el arrastre y la rueda van a él; con `Mayús` pulsada, el ratón vuelve a ser de Forja para seleccionar y copiar.
- Un clic en una línea con una ruta y su número (`src/main.rs:12:5`) abre el archivo ahí.
- Los atajos de Forja (`Ctrl+J`, `Ctrl+P`, `Ctrl+B`…) siguen siendo de Forja aunque estés en la terminal.
- **Tareas**: el menú Tareas detecta lo que tiene la carpeta y ofrece sus órdenes: Flutter (`flutter run` en cada dispositivo conectado, `pub get`, test, build apk), Gradle (build, clean, test, assembleDebug), Cargo (build, run, test) y los scripts de `package.json`.
- Con `flutter run` en marcha aparecen **Hot reload** y **Hot restart**. **Parar** termina el proceso; la X de su pestaña lo cierra.
- Al cerrar Forja se cierran también todos los procesos que lanzó.

## Esquema e historial del archivo

- **Esquema** (icono de árbol en el lateral): las clases, funciones, métodos y variables del archivo activo, sangrados según dónde están. La fila del símbolo donde está el cursor va marcada y un clic lleva a él. Lo da el servidor de lenguaje: sin servidor no hay esquema.
- **Historial** (icono de reloj en el lateral): los commits de git que tocaron el archivo activo, del más nuevo al más viejo, con fecha y autor; sigue al archivo aunque se haya renombrado. Un clic en uno muestra lo que cambió en ese archivo en ese commit. El botón de flechas lo vuelve a leer.
- **Pendientes** (icono de casilla en el lateral): todos los `TODO`, `FIXME`, `HACK` y `XXX` del proyecto, agrupados por archivo; un clic lleva a la línea. Se buscan en otro hilo al abrir el panel (respeta `.gitignore`); el botón de flechas vuelve a buscar. En Ajustes › General se añaden más marcas (por ejemplo `NOTA`).
- **Historial local** (arriba del mismo panel, «Guardado en Forja»): cada vez que guardas, Forja apunta una versión del archivo, aunque no uses git. Un clic en la fecha muestra qué cambia desde esa versión hasta lo que tienes ahora; la flecha curva vuelve a ella (queda sin guardar y `Ctrl+Z` lo deshace). Se guardan 30 días y como mucho 200 MB en total (se borran las más viejas); los archivos de más de 10 MB no entran.
- En el lateral solo la pestaña elegida lleva nombre; las demás lo muestran al pasar el ratón.

## Modo restringido

- Al abrir una carpeta en la que aún no has dicho que confías, sale un aviso arriba: **modo restringido**. En él, el agente del chat puede leer pero no escribir archivos ni ejecutar comandos, y las tareas del proyecto (npm, gradlew, cargo, flutter…) no se lanzan.
- Los servidores de lenguaje y la terminal funcionan igual.
- **Confiar en esta carpeta** lo quita para esa carpeta y todo lo que tiene dentro, y se recuerda. Hazlo solo con proyectos que sabes de dónde vienen: sus scripts pueden hacer cualquier cosa en tu equipo.
- Con un archivo suelto, sin carpeta abierta, no hay modo restringido.

## Git

- `Ctrl+Mayús+G` abre git en el lateral. Necesita `git` instalado en el equipo.
- Muestra la rama (la lista sirve para cambiar de rama) y una caja para crear una nueva.
- **Cambios**: cada archivo cambiado con su estado. Un clic en el nombre muestra sus diferencias. Marca las casillas de los que quieras incluir, escribe el mensaje y pulsa **Commit**.
- **Escribir el mensaje**: la IA del chat (el modelo elegido allí) lee las diferencias de los archivos marcados y rellena el mensaje, en el estilo de los últimos commits; revísalo antes del commit. Esas diferencias salen hacia el proveedor de IA, como lo que se manda en el chat. Si son enormes, solo se manda el principio (unos 40 000 caracteres) y se avisa.
- **Pull** y **Push** se ejecutan en la terminal, para que veas lo que dicen. Tras un pull, los archivos abiertos sin cambios se recargan.
- Si la carpeta no es un repositorio, ofrece crearlo.
- La barra de estado muestra la rama; un clic abre el panel de git.

### Git en el editor

- **Marcas en el margen**: junto a los números de línea, una barra verde marca las líneas añadidas desde el último commit, una azul las cambiadas y un triángulo rojo dónde se borraron. Se actualizan medio segundo después de dejar de escribir.
- **Autor de cada línea** (Ver › Autor de cada línea, desactivado de serie): al final de la línea del cursor, en gris, quién la cambió por última vez, hace cuánto y el mensaje de ese commit (git blame). Solo con el archivo guardado; las líneas nuevas dicen «Sin commit todavía».
- **Diferencias en dos columnas**: al ver los cambios de un archivo (panel Git), de un commit (Historial) o de una versión guardada, lo de antes sale a la izquierda y lo de después a la derecha, con lo borrado en rojo, lo añadido en verde y las líneas cambiadas una frente a otra.
- **Conflictos de un merge**: si un archivo tiene marcas `<<<<<<<` / `=======` / `>>>>>>>`, encima del editor aparece una barra para quedarse con lo de aquí, con lo que llega o con los dos, en el conflicto del cursor; la flecha va al siguiente. Se deshace con `Ctrl+Z`.
- **Problemas de todo el proyecto**: el contador de errores y avisos de la barra de abajo es del archivo activo; un clic abre la lista de todos los archivos que han revisado los servidores de lenguaje (también los que no están abiertos, si el servidor los revisa), con el activo primero. Un clic en uno lleva a él.

## Cuenta de GitHub

- Debajo del panel Git, el apartado **GitHub** conecta tu cuenta con un **token personal**: el enlace abre la página de GitHub para crearlo (uno «clásico» con el permiso `repo`, o uno de grano fino con Contents y Administration en lectura y escritura). Pégalo y pulsa **Conectar**. Se guarda en el Administrador de credenciales de Windows; **Desconectar** lo borra.
- **Publicar en GitHub**: crea el repositorio en tu cuenta (privado salvo que marques **Público**), lo añade como `origin` y sube la rama actual. Hace falta al menos un commit.
- **Clonar uno de tus repositorios**: **Ver mis repositorios** trae la lista (los 100 últimos tocados), se filtra escribiendo y **Clonar** lo baja a la carpeta de **En** (de serie, junto a la carpeta abierta) y lo abre.
- El token llega a git por variables de entorno solo para github.com: no queda en `.git/config` ni en la orden. Para subir cambios a repositorios que ya tienen remoto no hace falta: Push sigue igual.

## Chat con IA

- `Ctrl+L` abre el chat. La primera vez pide añadir un proveedor: Ajustes › Modelos y API keys.
- **Proveedores**: Anthropic, OpenAI, Google Gemini, Mistral, OpenRouter, NVIDIA NIM, Groq, DeepSeek, xAI, Together, Fireworks, Ollama (local, sin clave) y cualquier otro compatible con la API de OpenAI poniendo su URL.
- Las **claves** se guardan en el Administrador de credenciales de Windows, nunca en un archivo. Solo salen del equipo hacia su propio proveedor.
- Al guardar un proveedor, Forja le pide su lista de modelos. Elige el modelo en la lista de **debajo de la caja de texto**; a su lado está el modo de permisos. Ningún modelo viene elegido de serie; puedes fijar uno por defecto en Ajustes.
- `Ctrl+Intro` envía. **Parar** corta la respuesta.
- **Incluir el archivo abierto** manda el archivo activo con tu pregunta (cuesta tokens).
- **Adjuntar** (el clip, abajo a la izquierda): elige uno o varios archivos de texto que irán con el próximo mensaje. Salen encima de la caja; un clic en uno lo quita. Cada adjunto puede ocupar hasta 512 KB; las imágenes y otros binarios no se adjuntan.

## Conversaciones guardadas

- Cada conversación se guarda sola, por carpeta de proyecto, al enviar el primer mensaje y al acabar cada respuesta. No hay límite.
- El botón del reloj, arriba del chat, lista las conversaciones de la carpeta abierta, la más reciente primero. Un clic abre una: se ve entera y el modelo la retoma con tu siguiente mensaje (recuerda lo que se dijo, no lo que hizo con las herramientas).
- La papelera de cada una la borra (pide confirmación). Solo se borran así, a mano.
- El `+` empieza una conversación nueva. Las conversaciones se guardan en `%APPDATA%\forja\chats`.
- **Barra de contexto**: cuánto ocupa la conversación frente al máximo del modelo. Cuando pasa del 80 % se pone de otro color y aparece un botón para **resumir**: el modelo resume la conversación y se sigue con el resumen. En el menú `⋯` puedes corregir el tamaño de contexto del modelo.
- **Esfuerzo** (arriba del chat): cuánto piensa el modelo antes de responder (Bajo, Medio, Alto, Máx.). Más esfuerzo, más lento y más caro.

## Lo que puede hacer el agente

El modelo del chat puede trabajar en la carpeta abierta con estas herramientas:

- **Leer, listar y buscar** archivos: sin preguntar.
- **Escribir o editar** archivos y **ejecutar comandos**: según el modo de permisos.

Modos de permisos (la lista con el escudo, junto al modelo):

- **Preguntar siempre**: pide permiso cada vez que quiere escribir o ejecutar. Para escribir te enseña las diferencias antes.
- **Aceptar ediciones**: escribe sin preguntar; los comandos siguen pidiendo permiso.
- **Automático**: lo hace todo sin preguntar.
- **Planificación**: solo lee y propone un plan. Al acabar aparece **Aprobar el plan y ejecutarlo**.

Los comandos del agente se ejecutan en una terminal de Forja, a la vista. Tras una respuesta que cambió archivos aparece **Deshacer lo del agente**, que los deja como estaban antes de esa respuesta.

## Apariencia

Ajustes › Apariencia (`Ctrl+,`):

- **Diseños**: 7. Mezcla (el de serie), 1. Clásico, 2. Minimal y 3. Foco, cada uno con modo claro y oscuro. Puedes partir de uno, cambiar lo que quieras y guardarlo como diseño propio.
- Se puede cambiar: modo (claro, oscuro o el de Windows), colores, tema de colores del código, fuentes de la interfaz y del editor (las de Forja o cualquiera instalada en Windows), tamaños, alto de línea, zoom, lado del explorador y del chat, barra de estado, números de línea, densidad, esquinas, bordes y velocidad de las animaciones («Sin animación» incluida).
- Todo se ve en la vista previa antes de aplicarlo.
- **Paneles como tarjetas** (esquinas redondeadas y separación) y **barra de iconos vertical** en el borde del lateral: de serie en el diseño 7; se quitan en Distribución. En la barra de iconos, un clic en el icono abierto cierra el lateral y el engranaje de abajo abre los ajustes.
- En la barra de menús: una **caja de búsqueda** en el centro que abre la paleta de comandos y, a la derecha, tres botones para mostrar u ocultar el lateral, el panel de abajo y el chat (en color si están a la vista).
- La ventana se abre donde se cerró: mismo monitor, posición, tamaño y si estaba maximizada.

## Extensiones

- Ajustes › Extensiones: **Instalar desde un archivo…** (.wasm, .zip o .vsix) o **desde una carpeta…**. Descárgala donde quieras: Forja guarda su propia copia en `%APPDATA%\forja\extensiones`, así que después puedes borrar o mover el original. Los .zip y .vsix se descomprimen al instalarlos; si el archivo está dañado no se instala y, si ya había una versión, se queda la que estaba.
- La casilla de cada una la activa o desactiva; la papelera la quita (solo borra la copia de Forja).
- **Temas de color de VS Code**: si la extensión trae temas (un .vsix de un tema, o su carpeta), aparecen en Ajustes › Apariencia › Colores del código junto a los de Forja. Se usan los colores del código; el fondo y los paneles siguen siendo los del diseño de Forja. De las extensiones de VS Code solo se leen datos: nunca se ejecuta su código.
- **Snippets de VS Code**: los de las extensiones instaladas salen en la lista de autocompletado del lenguaje del archivo (con el icono de la pieza de puzle), también sin servidor de lenguaje. Al aceptar uno se inserta con la sangría de la línea y queda seleccionado su primer hueco (lo que hay que rellenar): escribe encima y pulsa **Tab** para pasar al siguiente; el último deja el cursor donde sigue el código. Si un hueco aparece varias veces, se escribe en todas a la vez. Esc deja de recorrerlos.
- **Gramáticas de VS Code**: los lenguajes que trae una extensión (sus archivos .tmLanguage.json) colorean sus archivos; si Forja ya tenía ese lenguaje, manda el de la extensión. Si una gramática no se puede leer, sale un aviso y el archivo se colorea como antes.
- **Extensiones con código (WebAssembly)**: traen un `forja.json` y un `.wasm`. Sus órdenes salen en el menú **Extensiones** y en la paleta (`Ctrl+Mayús+P`, con el icono de la pieza). Una orden trabaja con el archivo abierto: puede leerlo, cambiar el texto o la selección (se deshace con `Ctrl+Z`) y mostrar avisos. Corre aparte, sin congelar Forja, y si tarda demasiado se para sola.
- **Permisos**: una extensión solo puede leer o escribir archivos de la carpeta abierta, descargar de internet o lanzar programas si lo pide y tú lo apruebas. Al instalarla, Forja pregunta; luego se cambian con las casillas de cada permiso en Ajustes › Extensiones. Los programas se lanzan en la terminal de Forja, a la vista, y no en modo restringido.
- En la carpeta `ejemplos\mayusculas` del código de Forja hay una extensión de ejemplo (pasa la selección a mayúsculas) con su `.wat`, el texto de WebAssembly, para ver cómo se hace una.

## Crear una extensión

Hay dos clases de extensión, y una misma puede llevar las dos cosas:

- **De datos, como las de VS Code**: temas de color, snippets y gramáticas. No llevan código. Se declaran en un `package.json` con `contributes.themes`, `contributes.snippets`, `contributes.grammars` y `contributes.languages`, igual que en VS Code; un .vsix de un tema o de un lenguaje ya sirve tal cual.
- **Con código (WebAssembly)**: añaden órdenes que trabajan con el archivo abierto. Son las de este apartado.

**Qué hace falta**

- Un lenguaje que compile a WebAssembly (`.wasm`), el formato estándar del W3C que ejecutan los navegadores. Con **Rust** está probado (`rustup target add wasm32-unknown-unknown`); también sirven C o C++ (clang con `--target=wasm32`), Zig, TinyGo o AssemblyScript. Para algo muy pequeño se puede escribir a mano en `.wat`, el texto de WebAssembly.
- Una carpeta con dos archivos: `forja.json` y el `.wasm`.

**forja.json**

```json
{
  "title": "Contar",
  "wasm": "contar.wasm",
  "commands": [{"id": "contar", "title": "Contar líneas, palabras y caracteres"}],
  "permissions": []
}
```

- `title`: el nombre que se ve en el menú Extensiones y en la paleta.
- `wasm`: el archivo `.wasm`, relativo a la carpeta.
- `commands`: cada orden con un `id` (lo recibe la extensión) y un `title` (lo que se ve).
- `permissions`: los que necesite de `"disco"`, `"red"` y `"procesos"`. Sin ellos, las funciones de esos grupos devuelven -1.

**Qué tiene que tener el .wasm**

- Exportar su memoria como `memory` (Rust y C lo hacen solos) y una función `run()` sin parámetros. Forja llama a `run` cada vez que se elige una de sus órdenes; dentro, `command` dice cuál.
- Puede usar estas funciones, que Forja da en el módulo `forja` (todos los números son `i32`; los textos van en UTF-8 dentro de la memoria de la extensión):

| Función | Qué hace |
|---|---|
| `command(ptr, cap) -> largo` | El `id` de la orden elegida |
| `text(ptr, cap) -> largo` | Todo el texto del archivo abierto |
| `selection(ptr, cap) -> largo` | El texto seleccionado |
| `set_text(ptr, largo)` | Sustituye todo el texto |
| `set_selection(ptr, largo)` | Sustituye lo seleccionado |
| `notify(ptr, largo)` | Muestra un aviso (y queda en la campana) |
| `read_file(ruta, largo, ptr, cap) -> largo` | Lee un archivo de la carpeta abierta (permiso `disco`) |
| `write_file(ruta, largo, datos, largo) -> 0` | Escribe un archivo de la carpeta abierta (permiso `disco`; en modo restringido, -1) |
| `run(ptr, largo) -> 0` | Ejecuta una orden en la terminal de Forja, a la vista (permiso `procesos`) |
| `http_get(url, largo, ptr, cap) -> largo` | Descarga una dirección http(s) (permiso `red`, 20 s como mucho) |

- Las que devuelven datos los copian en `ptr` (como mucho `cap` bytes) y devuelven el largo **entero**: si es mayor que `cap`, no cabía; se vuelve a llamar con un búfer de ese tamaño. -1 es «sin permiso» y -2 «falló» (no existe, ruta fuera de la carpeta…).
- Las rutas son relativas a la carpeta abierta y no pueden salirse de ella (`..` o `C:\` dan -2).

**Ejemplo en Rust** (está entero en `ejemplos\contar` del código de Forja):

```rust
#[link(wasm_import_module = "forja")]
unsafe extern "C" {
    fn text(ptr: *mut u8, cap: i32) -> i32;
    fn notify(ptr: *const u8, len: i32);
}

#[unsafe(no_mangle)]
pub extern "C" fn run() {
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = unsafe { text(buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    if n > buf.len() {
        buf.resize(n, 0);
        n = unsafe { text(buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    }
    let t = String::from_utf8_lossy(&buf[..n.min(buf.len())]);
    let msg = format!("{} líneas, {} palabras", t.lines().count(), t.split_whitespace().count());
    unsafe { notify(msg.as_ptr(), msg.len() as i32) }
}
```

Su `Cargo.toml` lleva `crate-type = ["cdylib"]` en `[lib]`. Se compila con `cargo build --release --target wasm32-unknown-unknown` y el resultado, `target\wasm32-unknown-unknown\release\contar.wasm`, se copia junto a `forja.json`.

**Probarla**

1. Ajustes › Extensiones › **Instalar desde una carpeta…** y elige la carpeta (o un .zip con los dos archivos).
2. Si pide permisos, Forja pregunta. Luego se cambian con las casillas de Ajustes › Extensiones.
3. Abre un archivo y elige la orden en el menú **Extensiones** o en la paleta (`Ctrl+Mayús+P`).
4. Al cambiar el código, vuelve a compilar e instala otra vez: la nueva versión sustituye a la anterior.

**Límites**

- Cada orden corre aparte: Forja no se congela mientras trabaja. Si pasa de unos 2 000 millones de instrucciones, se para y avisa.
- Los cambios en el texto se aplican al acabar la orden, como un solo paso que se deshace con `Ctrl+Z`. Si el texto cambió mientras trabajaba, no se aplican (para no pisar lo que escribiste).
- En modo restringido, las órdenes de `run` no se lanzan.
- Si algo falla, el error sale en rojo en los avisos y en la campana.

## Teclado y accesibilidad

- **Alt** sola lleva el teclado a la barra de menús; luego ← y → cambian de menú, Intro lo abre y Esc vuelve al botón.
- `F6` y `Mayús+F6` recorren las zonas (lateral, editor, chat, terminal). Siempre se ve un anillo en el control que tiene el teclado.
- En el árbol de archivos, ↑ y ↓ se mueven, → abre una carpeta y ← la cierra o sube a la de arriba. Intro abre el archivo.
- Forja funciona con lectores de pantalla: el editor les da las líneas visibles con el cursor y la selección.

## Ajustes

- `Ctrl+,` abre Ajustes. La caja **Buscar en Ajustes** encuentra una opción por su nombre («números», «barra», «API key»…) y un clic lleva a su página.
- **General**: guardar automáticamente, ajuste de línea, autor de cada línea (git blame), añadir Forja a «Abrir con» del Explorador, qué sale al abrir Forja sin nada (la bienvenida o la última carpeta), avisar de versiones nuevas (desactivado de serie; mira una vez al abrir Forja) y los avisos silenciados.
- **Atajos**: cada orden de Forja con su atajo. Un clic en el atajo y luego la combinación nueva lo cambia (`Esc` cancela, `Retroceso` lo deja sin atajo); si otra orden lo usaba, se le quita y se avisa. **De serie** lo devuelve. Los menús y la paleta enseñan siempre el atajo vigente. Los del propio editor (`Ctrl+D`, `Ctrl+/`, `Alt+↑`…) van aparte, en **Editor**, y solo valen con el editor enfocado.

## Atajos de teclado

Estos son los de serie; se pueden cambiar en Ajustes › Atajos.


| Atajo | Qué hace |
|---|---|
| `F1` | Esta guía |
| `Ctrl+Mayús+P` | Paleta de comandos |
| `Ctrl+P` | Ir a archivo |
| `Ctrl+Mayús+O` | Abrir carpeta |
| `Ctrl+O` | Abrir archivo |
| `Ctrl+S` | Guardar |
| `Ctrl+W` | Cerrar pestaña |
| `Ctrl+Mayús+T` | Reabrir la pestaña cerrada |
| `Ctrl+Tab` / `Ctrl+Mayús+Tab` | Pestaña siguiente / anterior |
| `Ctrl+Z` / `Ctrl+Y` | Deshacer / rehacer |
| `Ctrl+X` / `Ctrl+C` / `Ctrl+V` | Cortar / copiar / pegar |
| `Ctrl+A` | Seleccionar todo |
| `Ctrl+D` | Añadir la siguiente coincidencia |
| `Ctrl+Mayús+L` | Cursor en todas las coincidencias |
| `Mayús+Alt+arrastrar` | Selección en columna |
| `Ctrl+/` | Comentar o descomentar |
| `Alt+Z` | Ajuste de línea |
| `Alt+clic` | Añadir un cursor |
| `Ctrl+Alt+↑` / `Ctrl+Alt+↓` | Cursor en la línea de arriba / abajo |
| `Esc` | Un solo cursor |
| `Alt+↑` / `Alt+↓` | Mover líneas |
| `Mayús+Alt+↓` | Duplicar líneas |
| `Ctrl+F` / `Ctrl+H` | Buscar / reemplazar en el archivo |
| `F3` / `Mayús+F3` | Siguiente / anterior coincidencia |
| `Ctrl+Mayús+F` | Buscar en el proyecto |
| `Ctrl+G` | Ir a línea |
| `F12` | Ir a definición |
| `Mayús+F12` | Referencias |
| `Alt+←` / `Alt+→` | Atrás / adelante |
| `F2` | Renombrar símbolo |
| `Ctrl+.` | Arreglos rápidos |
| `Ctrl+T` | Ir a un símbolo del proyecto |
| `Ctrl+Espacio` | Autocompletar |
| `Mayús+Alt+F` | Formatear documento |
| `Ctrl+Mayús+D` | Dividir el editor |
| `Ctrl+B` | Mostrar u ocultar el lateral |
| `Ctrl+Mayús+E` | Explorador |
| `Ctrl+Mayús+G` | Git |
| `Ctrl+L` | Chat |
| `Ctrl+J` | Terminal |
| `Ctrl+,` | Ajustes de apariencia |
| `F6` / `Mayús+F6` | Zona siguiente / anterior |
| `Ctrl+1` / `Ctrl+0` | Editor / lateral |
| `Alt` | Barra de menús |

## Consumo

- Ver › Consumo (o la paleta) abre una ventanita con la memoria de cada parte: Forja, cada servidor de lenguaje, cada terminal (con lo que haya lanzado), el visor web y cada PDF abierto, y el total. Se actualiza cada segundo mientras está abierta; cerrada no gasta nada.
- **Parar** cierra esa parte y devuelve su memoria: el servidor de lenguaje se queda parado hasta que pulses **Volver a arrancar**; la terminal termina su proceso; el visor web y el PDF se cierran.

## Dónde guarda Forja sus cosas

- **Ajustes**: `%APPDATA%\forja\ajustes.json` (apariencia, diseños propios, proveedores, posición de la ventana, avisos silenciados, recientes y la sesión). Si el archivo se estropea, Forja arranca con los ajustes de fábrica y no lo sobrescribe hasta que guardes algo.
- **Servidores de lenguaje propios**: `%APPDATA%\forja\lsp.toml`.
- **Copias**: `%APPDATA%\forja\copias` (`sin-guardar` con lo no guardado y `historial` con las versiones de cada archivo).
- **Modo portátil**: si junto a `forja.exe` hay una carpeta llamada `portable`, todo lo anterior (ajustes, conversaciones, extensiones, copias, datos del visor web) va dentro de ella en vez de a `%APPDATA%\forja`, y PDFium a `portable\cache`. Así Forja se lleva en un USB sin dejar nada en el equipo. Sin esa carpeta, todo sigue como siempre. Ajustes › Acerca de dice dónde están los datos.
- **Claves de IA**: Administrador de credenciales de Windows, con nombres `forja/key/<proveedor>`. Se pueden ver o borrar desde el Panel de control.

## Instalar y actualizar

- **La primera vez** que abres Forja sale una guía corta (se puede saltar): claro u oscuro y diseño, instalarla en el equipo, añadir una IA y abrir una carpeta.
- **Instalar en el equipo**: si abres `forja.exe` desde otra carpeta (por ejemplo, Descargas), Forja pregunta una vez si instalarse: se copia en `%LOCALAPPDATA%\Programs\Forja`, con acceso en el menú Inicio (y en el escritorio, si marcas la casilla) y en «Abrir con», sin ser administrador. «No volver a preguntar» lo deja para Ajustes › General › Sistema, donde también está **Instalar en este equipo**.
- **Desinstalar**: desde Configuración › Aplicaciones de Windows. Borra el programa, sus accesos y «Abrir con», y pregunta si borrar también tus ajustes.
- **Actualizar**: al abrir, Forja mira si hay una versión nueva (se quita en Ajustes › General). Si la hay, la campana lo dice con **Actualizar**: la baja, comprueba que su huella coincide con la que da GitHub y la cambia por la que usas, esté donde esté (instalada, suelta o portátil). Luego pregunta si reiniciar; si no, la nueva se usa la próxima vez. Tus ajustes no se tocan. Si la carpeta no deja escribir, instala Forja y actualiza desde la instalada.

## Problemas frecuentes

- **«No se puede ejecutar esta aplicación en el equipo» al usar «Abrir con»**: en «Abrir con › Buscar otra aplicación» se eligió el acceso directo (`Forja.lnk`) en vez de `forja.exe`. Pulsa **Añadir Forja a «Abrir con»** en Ajustes › General: Forja se apunta con su exe y quita esa entrada rota. Si usas el `forja.exe` de la carpeta de compilación (`target`), cópialo antes a una carpeta fija: al compilar se reescribe y mientras tanto no abre.
- **Para avisar de un fallo**, escribe a pepelacor847@gmail.com (también en Ajustes › Acerca de y licencias): qué hacías, qué esperabas y qué pasó, y si puedes, una captura.

- **No autocompleta ni marca errores**: mira la barra de estado. Si dice que no hay servidor, instala el del lenguaje y comprueba que su orden funciona en una consola (o ponla en `lsp.toml`).
- **El chat no responde**: revisa en Ajustes › Modelos y API keys que la clave está guardada y es de ese proveedor (Forja avisa si no lo parece) y pulsa «Cargar modelos» para probarla.
- **Un archivo sale en solo lectura**: tiene bytes que no son texto. Lee el aviso de arriba del editor antes de pulsar «Editar igualmente».
- **El menú Tareas está vacío**: abre la carpeta del proyecto (la que tiene `pubspec.yaml`, `gradlew`, `Cargo.toml` o `package.json`), no una subcarpeta.
- **Forja se cerró de golpe**: al volver a abrirla, enseña un informe con qué falló y dónde en el código, la versión y el sistema (nunca tus archivos ni claves; tu carpeta personal sale como «~»). Puedes mandarlo por correo, abrir un aviso en GitHub ya rellenado o no mandarlo.
- **Arranque seguro**: si las dos últimas veces Forja no llegó a abrirse, la siguiente arranca sin extensiones ni las pestañas de la sesión (que siguen guardadas) y lo explica. «Volver a lo normal» la cierra y la abre como siempre.
- **Los errores** salen con una frase normal; **Ver detalles** (en el aviso o en la campana) enseña el texto técnico completo para copiarlo.
- **Un archivo cambió fuera y no se ve**: Forja mira el disco al volver a la ventana. El botón de flechas del explorador vuelve a leer las carpetas.
