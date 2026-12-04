# Arquitectura

rRsReadLine se divide en un núcleo independiente del shell, un binario con un
protocolo de línea de comandos y adaptadores por shell que se generan con
`rrsreadline init <zsh|bash>`.

## Núcleo (`src/`)

1. `src/config.rs`: lee `$XDG_CONFIG_HOME/rrsreadline/config.toml` si existe
   (si no, `~/.config/rrsreadline/config.toml`) de forma tolerante: un error de sintaxis
   TOML o un valor inválido vuelven al valor predeterminado correspondiente y
   generan advertencias legibles (claves desconocidas, tipos incorrectos,
   errores de sintaxis) que muestra `rrsreadline doctor`. También resuelve el
   archivo de historial con esta precedencia: `history_file` explícito en la
   configuración, después `--history-file` (el `$HISTFILE` del shell) y por
   último el valor predeterminado del shell (`~/.zsh_history` o
   `~/.bash_history`).
2. `src/history.rs`: lee el historial como bytes y lo decodifica entrada por
   entrada según un `HistoryFormat` explícito. Para Zsh deshace el *metafy*
   (el byte Meta `0x83` indica que el siguiente byte está combinado con `0x20`
   mediante XOR), acepta líneas `: <inicio>:<duración>;comando` y líneas
   simples, y une los comandos multilínea (guardados con una barra invertida al
   final de cada línea de continuación) en una sola entrada con `\n`. Para Bash
   omite las líneas de marca de tiempo de `HISTTIMEFORMAT` (`#` seguido solo de
   dígitos). Las entradas que siguen sin ser UTF-8 válido se omiten en lugar de
   mostrarse con U+FFFD.
3. `src/matching.rs`: produce sugerencias por prefijo o contenido, de la más
   reciente a la más antigua, sin duplicados, aplicando el límite después de
   deduplicar y sin devolver nunca una sugerencia igual a la consulta.

El núcleo solo **lee** el historial; nunca lo modifica. El shell sigue siendo
el dueño de su archivo de historial.

## Protocolo entre adaptadores y binario

Los adaptadores invocan el binario en cada pulsación:

```sh
rrsreadline suggest [--shell zsh|bash] [--history-file PATH] [--] <consulta...>
```

- Las opciones pueden ir en cualquier orden antes de la consulta; `--` termina
  las opciones y el resto de argumentos, unidos con un espacio, forman la
  consulta. `suggest <consulta>` y `suggest --shell bash <consulta>` siguen
  funcionando.
- `--history-file` está pensado para recibir el `$HISTFILE` del shell; un
  valor vacío equivale a no indicarlo.
- La salida es una sugerencia por línea. Por eso el protocolo es **basado en
  líneas**: las entradas multilínea nunca se imprimen.
- Si el archivo de historial no existe, no imprime nada y termina con código 0
  (se ejecuta en cada pulsación, así que no debe llenar stderr). Un shell
  desconocido termina con código 2; cualquier otro error se informa en stderr
  con código 1.

`rrsreadline doctor [--shell zsh|bash] [--history-file PATH]` muestra la
versión, la ruta de configuración y si existe y se pudo interpretar, las
advertencias, la configuración efectiva, el historial resuelto con su número de
entradas y si el locale parece UTF-8. Termina con código 1 si encuentra
errores.

## Adaptadores (`src/shell/`)

Cada adaptador genera un script propio y es responsable de la navegación, la
selección, el renderizado y las teclas; el binario no guarda estado entre
llamadas.

La integración Zsh usa ZLE y `POSTDISPLAY`. La integración Bash requiere Bash
4+ con `bind -x` y Readline, y dibuja un bloque ANSI bajo el prompt. El Bash
3.2 distribuido con macOS no permite la actualización efectiva de
`READLINE_LINE` desde un binding, por lo que no puede ofrecer la integración
completa. Ambas integraciones tienen pruebas PTY y se validan en macOS y Linux
mediante CI. La vista de predicciones mantiene un estado visible/oculto: Escape
la oculta, Up/Down recupera el historial nativo cuando está oculta y F2 permite
alternar la vista en Zsh sin modificar el buffer.

Windows no es un objetivo inmediato: PSReadLine ya ofrece una solución nativa
de historial y predicción. El núcleo sigue sin dependencias de Windows para
que una futura integración propia siga siendo posible.

## Decisiones pendientes

- Representar comandos multilínea en el protocolo (hoy se omiten).
- Búsqueda fuzzy opcional.
- Redimensionado correcto de la vista de predicciones.
