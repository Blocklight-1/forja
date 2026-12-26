# Contribuir a Forja

¡Gracias por querer ayudar! Estas son las normas, cortas.

## Avisar de un fallo

Abre un [aviso de fallo](https://github.com/Blocklight-1/forja/issues/new?template=fallo.yml) o escribe a **pepelacor847@gmail.com**. Lo que más ayuda:

- qué hacías, qué esperabas y qué pasó;
- la versión (Ajustes › Acerca de y licencias) y tu Windows;
- una captura, o el archivo que lo provoca si puedes compartirlo.

## Proponer una mejora

Abre una [sugerencia](https://github.com/Blocklight-1/forja/issues/new?template=sugerencia.yml) antes de escribir código grande, para hablarlo primero.

## Compilar y probar

```powershell
.\compilar.ps1                # tests y compilación en release
.\medir-ram.ps1               # memoria en reposo (no debe subir)
.\prueba-larga.ps1            # uso largo durante un minuto (no debe crecer)
```

## Cómo se escribe el código

- **El cambio completo más pequeño.** Nada «por si acaso». Si algo tiene un límite conocido, un comentario `shortcut: <el límite>, <cuándo mejorarlo>`.
- **Tests** para la lógica que no sea trivial.
- **Memoria y CPU**: en reposo, cero CPU; la interfaz nunca espera a un proceso; la RAM base no sube. Los visores no gastan nada cerrados.
- **Multiplataforma**: crates multiplataforma antes que llamadas a Windows; lo que tenga que ser de Windows va tras `#[cfg(windows)]` con una alternativa para Linux.
- **Textos de la interfaz en castellano**, claros y sin jerga. La guía (`crates/app/assets/ayuda.md`) se actualiza con cada función nueva.
- **Iconos solo de [Phosphor](https://phosphoricons.com)** (MIT). De otros editores se pueden tomar ideas, nunca su nombre, logo, iconos ni textos.
- Si añades un crate, regenera las licencias con `py licencias.py`.

## Licencia de las aportaciones

Forja se publica con la [licencia PolyForm Noncommercial 1.0.0](LICENSE.md). **Al enviar una aportación (código, textos, imágenes…) aceptas que se publique con esa licencia y que el autor de Forja pueda, además, licenciarla con otras condiciones** (por ejemplo, para un uso comercial). Sin esto no se pueden aceptar cambios.
