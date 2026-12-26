# Historial de versiones

Forja crece por hitos. Cada uno se cierra midiendo la memoria: si sube, no sale.

## v0.15.0 (hito 15) — diciembre de 2026

- **Se instala y se actualiza sola**: la primera vez ofrece instalarse en tu usuario (menú Inicio, «Abrir con» y desinstalar desde Configuración › Aplicaciones, sin administrador). Cuando sale una versión nueva, la campana ofrece **Actualizar**: la baja, comprueba su huella y pregunta si reiniciar. Tus ajustes no se tocan.
- **Guía de la primera vez**: aspecto, instalar, añadir una IA y abrir una carpeta. Se puede saltar.
- **Errores que se entienden**: una frase normal («no hay permiso», «otro programa lo tiene abierto»…) y **Ver detalles** con el texto técnico para copiarlo.
- **Si Forja se cierra de golpe**, al volver enseña qué falló (sin tus archivos ni claves) y puedes mandarlo por correo o como aviso en GitHub. Si dos arranques seguidos no llegan a abrirse, el siguiente es un **arranque seguro** sin extensiones.
- **Más rápida**: cada frame con un archivo de código tarda unas 40 veces menos (antes buscaba en el disco en cada frame) y los archivos grandes se abren antes.
- **Barra de título oscura** con el modo oscuro.
- **Menos ruido**: «Seguir» solo encima de `.log` y `.txt` (en los demás, Ver › Seguir el archivo), la ruta solo si el archivo está en una subcarpeta y avisos más cortos en la barra de estado.
- **Arreglos**: guardar en hexadecimal ya no congela la ventana; seguir un registro no llena el deshacer; el ajuste de línea cuenta bien tabuladores y caracteres anchos; las celdas de CSV con saltos de línea ya no parten la fila.
- **Linux, experimental y sin garantías**: se compila y pasa los tests en GitHub, sin probar aún en una ventana y todavía sin visor web.

## Hito 14 — diciembre de 2026

- **Con el ajuste de línea, ↑↓ van fila a fila**, como se ven.
- **Los atajos del propio editor** (`Ctrl+D`, `Ctrl+/`, `Alt+↑↓`…) se cambian en Ajustes › Atajos.
- **Cada carpeta recuerda su sesión**: pestañas, la activa y dónde estaba el cursor. Al abrir Forja sin nada sale la bienvenida (o, si lo prefieres, la última carpeta).
- **Pendientes**: todos los TODO, FIXME, HACK y XXX del proyecto en el lateral.
- **El mensaje del commit lo escribe la IA** del chat, a partir de los cambios marcados.
- **CSV como tabla**: cabecera fija, ordenar y editar celdas.
- **Seguir un registro** en vivo; los `.log` se abren ya siguiéndose y los enormes, solo con su final.
- **Peticiones `.http`** con «▶ Enviar» y la respuesta en un panel.
- **PDF con contraseña**: abrirlos, y ponerla o quitarla en una copia nueva. Seleccionar texto entre páginas.
- **Ratón en la terminal** para vim, htop y compañía.
- **Visor hexadecimal** para binarios de cualquier tamaño, que también edita (con aviso y copia del original).
- **Cuenta de GitHub** con un token: publicar el proyecto y clonar tus repositorios.
- **Añadir Forja a «Abrir con»** del Explorador desde Ajustes.

## Hito 13

- Comentar con `Ctrl+/`, ajuste de línea, todas las coincidencias, selección en columna, guías de sangría y paréntesis de colores.
- Menú contextual del árbol (renombrar, Papelera, copiar ruta…), soltar archivos en la ventana, reabrir la pestaña cerrada y autoguardado.
- Buscar, reemplazar y git en otro hilo: la ventana nunca se congela.
- Arreglos rápidos, ayuda de parámetros, pistas en línea, buscar símbolo en el proyecto y la ruta encima del editor.
- Marcas de git en el margen, autor de cada línea, diferencias lado a lado y resolver conflictos.
- Cerrar sin perder lo no guardado e historial local de cada archivo.
- Visores de imágenes, web y PDF; terminal de verdad con colores; panel de consumo.
- Buscador en Ajustes, atajos configurables y modo portátil.

## Hito 12

- Menús completos, atrás y adelante, guía con `F1`.
- Esquema e historial del archivo, bienvenida, sesión y recientes, campana de avisos.
- Conversaciones guardadas y adjuntos en el chat.
- Barra de iconos, tarjetas y botones de disposición; modo restringido; extensiones con código en WebAssembly.

## Hitos 9 a 11

- Paréntesis pareja, mover y duplicar líneas, editor dividido.
- Documentación al pasar el ratón, renombrar y referencias.
- Agente con modos de permisos, edición por trozos y comandos en la terminal.
- Editor propio: varios cursores, plegado y archivos de 100 000 líneas fluidos.
- Codificaciones (UTF‑16, Windows‑1252) y uso completo con teclado.

## Hitos 1 a 8

- Abrir, editar y guardar cualquier texto, con pestañas y árbol de carpetas.
- Resaltado para unos 200 lenguajes y Markdown con vista previa.
- Servidores de lenguaje: errores, autocompletado, ir a definición y formatear.
- Tareas de Flutter, Gradle, Cargo y npm, y terminal.
- Chat con IA de varios proveedores, con herramientas.
- Paleta de órdenes, ir a archivo, buscar en el proyecto, git y apariencia a tu gusto.
