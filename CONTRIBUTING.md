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

## Licencia de las aportaciones

Forja se publica con la [licencia PolyForm Noncommercial 1.0.0](LICENSE.md). **Al enviar una aportación (código, textos, imágenes…) aceptas que se publique con esa licencia y que el autor de Forja pueda, además, licenciarla con otras condiciones** (por ejemplo, para un uso comercial). Sin esto no se pueden aceptar cambios.
