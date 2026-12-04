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
- [ ] Búsqueda fuzzy opcional.
- [ ] Caché del historial en el binario, invalidada por `mtime`.
- [ ] Opción de `suggest` para sanear caracteres de control en la salida.
- [ ] Representar comandos multilínea en el protocolo.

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
- [x] Caché de sugerencias por consulta.
- [x] Marcador ASCII fuera de locales UTF-8.
- [x] Redibujado y redimensionado delegados en ZLE mediante `POSTDISPLAY`.
- [ ] Recortar las sugerencias largas al ancho de la terminal.
- [ ] Probar manualmente en Terminal.app, iTerm2 y terminales compatibles.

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
- [ ] Modo de comandos de vi.
- [ ] Comprobar la versión mínima (4.4) en el script generado y en el
      instalador.
- [ ] Ancho de visualización de caracteres anchos.

## Fase 4 — Distribución multiplataforma

- [x] CI para macOS y Linux.
- [x] Binarios para Intel y ARM64.
- [x] Binarios Linux estáticos con musl.
- [x] Instalación verificada mediante checksum SHA-256.
- [x] Documentación de instalación y configuración.
- [x] MSRV declarada y comprobada en CI, `cargo-deny` y Dependabot.
- [x] Pruebas PTY con aserciones sobre la pantalla renderizada (`vt100`).
- [x] Registro de cambios (`CHANGELOG.md`).

## Fase 5 — Otros shells

- [ ] Adaptador para Fish.

Windows queda fuera del objetivo inmediato porque PSReadLine ya cubre esa
experiencia. El núcleo seguirá preparado para una futura integración nativa.
