# Roadmap

## Fase 1 — Núcleo

- [x] Crear crate Rust.
- [x] Implementar matching por prefijo y contains.
- [x] Implementar la selección y navegación en los adaptadores de shell.
- [x] Deduplicar comandos repetidos y aplicar el límite después de deduplicar.
- [x] No sugerir nunca una entrada igual a la consulta.
- [x] Separar la vista de predicciones de la navegación del historial nativo.
- [x] Cargar el historial de forma robusta: UTF-8 por entrada, *metafy* y
      comandos multilínea de Zsh, marcas de tiempo de Bash. rRsReadLine solo
      lee el historial; nunca lo escribe.
- [x] Configuración XDG tolerante a errores y comando `rrsreadline doctor`.
- [x] Contrato de `suggest` con `--history-file` y `--`; los adaptadores pasan
      el `$HISTFILE` del shell.
- [x] Búsqueda fuzzy opcional (`matching = "fuzzy"`): subsecuencia ordenada,
      puntuada por calidad de la coincidencia y antigüedad.
- [x] Caché del historial en el binario: decidido no tenerla. La lectura hacia
      atrás con salida anticipada deja `prefix`/`contains` en unos 3 ms con
      cualquier tamaño de historial, y una caché por `mtime` se invalidaría
      tras cada comando (ver `docs/ARCHITECTURE.md`).
- [x] Sanear caracteres de control en la salida: el campo de visualización de
      `suggest --display-width` (los adaptadores ya no sanean por su cuenta).
- [x] Representar comandos multilínea en el protocolo (`suggest --null`).
- [x] Recortar por ancho de visualización real (`unicode-width`), con `…`.
- [x] Leer el historial de Fish.
- [x] Conservar las líneas UTF-8 sin *metafy* que otras herramientas añaden a
      un historial de Zsh.
- [x] Leer los comandos multilínea de Bash guardados con `HISTTIMEFORMAT` y
      `shopt -s lithist`.
- [x] Terminar sin error cuando `stdout` está cerrado (`doctor | head`).

## Fase 2 — macOS y Zsh

- [x] Definir adaptador ZLE.
- [x] Mostrar sugerencias debajo del buffer.
- [x] Navegar y aceptar sugerencias.
- [x] Ocultar predicciones con Escape y alternarlas con F2 en Zsh.
- [x] Aceptar sin ejecutar y ocultar la lista hasta editar la línea.
- [x] Borrar la lista antes de ejecutar, con Ctrl-C (`TRAPINT` encadenado) y
      con Ctrl-G.
- [x] Convivir con otros plugins: `add-zle-hook-widget`, sin redefinir
      widgets estándar y con los widgets previos como alternativa.
- [x] Caché de sugerencias por consulta y ancho.
- [x] Marcador ASCII fuera de locales UTF-8.
- [x] Redibujado delegado en ZLE mediante `POSTDISPLAY`.
- [x] Recortar las sugerencias largas al ancho de la terminal (protocolo v2).
- [x] Limitar la lista a las filas bajo el prompt y desplazarla con el
      elemento resaltado.
- [x] Sugerir y aceptar comandos multilínea.
- [ ] Probar manualmente en Terminal.app, iTerm2 y terminales compatibles
      (`scripts/try.sh` permite hacerlo sin tocar la instalación).
- [ ] Actualizar la lista al cambiar el tamaño de la terminal sin esperar a
      la siguiente tecla.
- [ ] Medir la altura del prompt con `PROMPT_SUBST` (hoy el texto `$(...)`
      se cuenta sin expandir).

## Fase 3 — Bash

- [x] Implementar el adaptador Bash independiente.
- [x] Añadir pruebas PTY para Bash.
- [x] Documentar la incompatibilidad del Bash 3.2 incluido con macOS.
- [x] Probar Bash 4.4 a 5.3 (Homebrew en macOS, CI en Linux, imágenes
      oficiales para 4.4–5.2).
- [x] Aceptar sin ejecutar y borrar la lista antes de cualquier salida
      (Enter, Ctrl-C, Ctrl-G, Enter vacío).
- [x] Dibujar la lista al final de la terminal, con el ancho del prompt, líneas
      ajustadas y el tamaño actual de la terminal; recortar sugerencias largas.
- [x] Volver al historial nativo de Readline con la lista oculta o vacía.
- [x] Sin trampa `DEBUG`; `PROMPT_COMMAND` encadenado (cadena o array).
- [x] *Bracketed paste*, ráfagas de teclas y entrada UTF-8.
- [x] Comprobar la versión mínima (4.4) en el script generado y en el
      instalador.
- [x] Protocolo v2: ancho de visualización de caracteres anchos y filas
      dinámicas (`max_suggestions` sin volver a evaluar `init`).
- [x] Desplazar la lista con el elemento resaltado.
- [x] Sugerir, previsualizar y aceptar comandos multilínea.
- [x] Modo vi: `vi-insert` soportado (`set -o vi` antes o después de `init`);
      `vi-command` mantiene el historial nativo.
- [ ] Repetir con `.` (modo vi) el texto insertado por el adaptador.
- [ ] Editar el texto de una búsqueda Ctrl-R con Backspace y acumular cortes
      consecutivos en el *kill ring*.
- [ ] Probar manualmente en Terminal.app, iTerm2 y terminales compatibles.

## Fase 4 — Distribución multiplataforma

- [x] CI para macOS y Linux.
- [x] Binarios para Intel y ARM64.
- [x] Binarios Linux estáticos con musl.
- [x] Instalación verificada mediante checksum SHA-256.
- [x] Documentación de instalación y configuración.
- [x] MSRV declarada y comprobada en CI, `cargo-deny` y Dependabot.
- [x] Pruebas PTY con aserciones sobre la pantalla renderizada (`vt100`).
- [x] Registro de cambios (`CHANGELOG.md`).
- [x] `scripts/try.sh`: probar una compilación o una versión en un entorno
      aislado, e instalarla o restaurarla.
- [x] Comparativa antes/después con shells reales (`scripts/showcase.sh`).
- [ ] Publicar una versión con el protocolo v2 y el adaptador de Fish (el
      instalador con `--shell fish` lo necesita).

## Fase 5 — Otros shells

- [x] Adaptador para Fish 4.0+ (`rrsreadline init fish`): asignaciones
      envueltas como asignaciones de usuario, modo vi de inserción, comandos
      multilínea, recorte por ancho, desplazamiento de la lista y
      autosugerencias de fish desactivadas.
- [x] Instalador con `--shell fish` (`conf.d/rrsreadline.fish`) y fish 4 en
      CI.
- [ ] Fish: mantener la lista tras un redibujado completo del prompt (prompts
      asíncronos, `commandline -f repaint`), que hoy la borra hasta la
      siguiente tecla.
- [ ] Probar manualmente Fish en Terminal.app, iTerm2 y terminales
      compatibles.

Windows queda fuera del objetivo inmediato porque PSReadLine ya cubre esa
experiencia. El núcleo seguirá preparado para una futura integración nativa.
