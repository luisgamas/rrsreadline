# Arquitectura

rRsReadLine se divide en tres piezas:

1. Un **núcleo** en Rust independiente del shell (`src/config.rs`,
   `src/history.rs`, `src/matching.rs`).
2. Un **binario** (`src/bin/rrsreadline.rs`) con un contrato de línea de
   comandos sencillo: `init`, `suggest` y `doctor`.
3. **Adaptadores** por shell (`src/shell/zsh.rs`, `src/shell/bash.rs`) que
   generan un script con `rrsreadline init <zsh|bash>`. El script incluye la
   ruta absoluta del binario que lo generó.

El binario no guarda estado entre llamadas: cada adaptador es responsable de
la navegación, la selección, el renderizado y las teclas, y llama a
`rrsreadline suggest` cuando cambia el texto anterior al cursor.

## Núcleo (`src/`)

### Configuración (`src/config.rs`)

- Lee `$XDG_CONFIG_HOME/rrsreadline/config.toml` si ese archivo existe y, si
  no, `~/.config/rrsreadline/config.toml`. Un `XDG_CONFIG_HOME` relativo se
  ignora, como exige la especificación XDG.
- La lectura es tolerante: un error de sintaxis TOML deja todos los valores
  predeterminados, y un valor de tipo o rango incorrecto solo afecta a esa
  clave. Los problemas (sintaxis con su ubicación, tipos incorrectos, claves
  desconocidas, `history_file` vacío) se devuelven como advertencias legibles
  que muestra `rrsreadline doctor`.
- Claves: `matching` (`prefix` o `contains`), `max_suggestions` (10 por
  defecto), `case_sensitive` (falso por defecto) e `history_file`.
- Resuelve el archivo de historial con esta precedencia: `history_file`
  explícito en la configuración, después `--history-file` (el `$HISTFILE` del
  shell) y por último el valor predeterminado del shell (`~/.zsh_history` o
  `~/.bash_history`). Se expande un `~` inicial.

### Historial (`src/history.rs`)

El historial se lee como bytes y se decodifica entrada por entrada según un
`HistoryFormat` explícito, así que una línea con UTF-8 inválido no impide usar
el resto del archivo.

- **Zsh**: primero deshace el *metafy* (el byte Meta `0x83` indica que el
  siguiente byte está combinado con `0x20` mediante XOR). Después une los
  comandos multilínea, que Zsh guarda con una barra invertida al final de cada
  línea salvo la última, en una sola entrada con `\n`, como hace
  `readhistline`. Acepta líneas `: <inicio>:<duración>;comando`
  (`EXTENDED_HISTORY`) y líneas simples.
- **Bash**: una entrada por línea; omite las marcas de tiempo de
  `HISTTIMEFORMAT` (`#` seguido solo de dígitos).
- Las entradas que siguen sin ser UTF-8 válido se omiten y se cuentan (no se
  muestran con U+FFFD); las vacías se descartan.

El núcleo solo **lee** el historial; nunca lo modifica. El shell sigue siendo
el dueño de su archivo de historial.

### Coincidencias (`src/matching.rs`)

`Matcher` recorre el historial de la entrada más reciente a la más antigua y
devuelve las que empiezan por la consulta (`prefix`) o la contienen
(`contains`), con o sin distinguir mayúsculas. Elimina duplicados, aplica
`max_suggestions` después de deduplicar y nunca devuelve una entrada igual a
la consulta (aceptarla no cambiaría nada).

## Contrato de línea de comandos

```sh
rrsreadline init <zsh|bash>
rrsreadline suggest [--shell zsh|bash] [--history-file PATH] [--] <consulta...>
rrsreadline doctor [--shell zsh|bash] [--history-file PATH]
rrsreadline --version | --help
```

`suggest` es el protocolo entre los adaptadores y el binario:

- Las opciones pueden ir en cualquier orden (también como `--opción=valor`)
  antes de la consulta; `--` termina las opciones y el resto de argumentos,
  unidos con un espacio, forman la consulta. `suggest <consulta>` y
  `suggest --shell bash <consulta>` siguen funcionando. Sin `--shell`, se usa
  el formato de Zsh.
- `--history-file` recibe el `$HISTFILE` del shell; un valor vacío equivale a
  no indicarlo. Los adaptadores siempre lo pasan y siempre terminan las
  opciones con `--`.
- La salida es una sugerencia por línea, de la más reciente a la más antigua.
  El protocolo es **basado en líneas**: las entradas multilínea nunca se
  imprimen. Una consulta vacía no imprime nada.
- Si el archivo de historial no existe, no imprime nada y termina con código 0
  (se ejecuta en cada pulsación, así que no debe llenar stderr). Un error de
  uso (por ejemplo, un shell desconocido) termina con código 2; cualquier otro
  error se informa en stderr con código 1. Los adaptadores descartan stderr
  para no corromper el prompt; `doctor` es la herramienta de diagnóstico.

`doctor` muestra la versión, el shell (de `--shell`, de `$SHELL` o Zsh por
defecto), la ruta de configuración y si existe y se pudo interpretar, las
advertencias, la configuración efectiva, el historial resuelto con su origen y
número de entradas (y cuántas son multilínea o UTF-8 inválido) y si el locale
(`LC_ALL`, `LC_CTYPE`, `LANG`) parece UTF-8. Termina con código 1 si encuentra
errores (por ejemplo, un historial inexistente o una configuración que no se
puede interpretar).

`init bash` lee la configuración para fijar en el script el número máximo de
filas de la lista (`max_suggestions`); `init zsh` no depende de ella.

## Adaptadores (`src/shell/`)

Ambos adaptadores implementan el mismo modelo de interacción: la lista aparece
al escribir; Up/Down resaltan; Enter o Tab sobre un elemento resaltado lo
aceptan en la línea sin ejecutarlo y ocultan la lista hasta que la línea se
edita; ejecutar, Ctrl-C, Ctrl-G o un Enter vacío borran la lista antes de que
aparezca cualquier salida; Escape oculta la lista y devuelve Up/Down al
historial nativo. Los dos usan `❯` como marcador si el locale es UTF-8 y `>`
en caso contrario.

### Zsh (`src/shell/zsh.rs`)

Requiere Zsh 5.3 o posterior; en versiones anteriores el script muestra un
error y no asigna nada.

- **Renderizado**: la lista se escribe en `POSTDISPLAY` desde el hook
  `line-pre-redraw`, así que ZLE se encarga de dibujarla, redibujarla y
  adaptarla al tamaño de la terminal. El adaptador solo borra `POSTDISPLAY`
  cuando contiene lo que él mismo escribió.
- **Hooks**: `line-init`, `line-pre-redraw` y `line-finish` se registran con
  `add-zle-hook-widget`, de modo que conviven con los hooks de otros plugins.
  No se redefine ningún widget estándar (`accept-line`, `up-line-or-history`,
  ...).
- **Teclas y widgets previos**: al evaluar el script se lee `bindkey -M` de
  los keymaps `main`, `emacs` y `viins` y se guarda, por `keymap:teclas`, el
  widget que tenía cada tecla. Se asignan widgets propios a Up/Down (modo
  normal, modo de cursor de aplicación y `kcuu1`/`kcud1` de terminfo), Enter,
  Tab y Ctrl-G (solo si era `send-break`) en `emacs` y `viins`; F2 y Shift-Tab
  solo si están libres; Escape solo en `emacs`, si está libre y si
  `RRSREADLINE_BIND_ESCAPE` no vale `0`. Cuando la lista no está visible o no
  hay elemento resaltado, cada widget ejecuta el widget previo (por ejemplo
  `up-line-or-beginning-search`) o el estándar si no había ninguno.
- **Estado**: el elemento resaltado, la lista oculta por Escape/F2 o por el
  historial nativo (hasta que cambia el texto anterior al cursor) y la lista
  suprimida tras aceptar o ejecutar (hasta que cambia `BUFFER`). En `vicmd` la
  lista se oculta.
- **Caché por consulta**: las sugerencias se guardan junto con la consulta que
  las produjo y se invalidan en cada `line-init`; navegar, alternar con F2 o
  redibujar no vuelve a ejecutar el binario.
- **Ejecutar sin restos**: Enter sin elemento resaltado suprime la lista y
  fuerza un redibujado (`zle -R`) antes de ejecutar el widget de aceptación
  previo, para que la salida empiece en la fila siguiente al prompt. El hook
  `line-finish` cubre los demás widgets que terminan la línea, y Ctrl-G se
  envuelve igual.
- **Ctrl-C**: no ejecuta `line-finish`, así que se instala una función
  `TRAPINT` que borra la lista. Si ya existía una función `TRAPINT`, se
  conserva y se encadena; un `trap '...' INT` en forma de texto no se toca
  (en ese caso Ctrl-C puede dejar la lista en pantalla).
- Volver a evaluar el script es idempotente.

### Bash (`src/shell/bash.rs`)

Bash no tiene un equivalente a `POSTDISPLAY`, así que el adaptador dibuja un
bloque ANSI bajo la línea desde manejadores `bind -x`. Requiere Bash 4.4 o
posterior (`READLINE_LINE`/`READLINE_POINT` modificables y `${PS1@P}`); el
Bash 3.2 de macOS no sirve.

- **Secuencias privadas**: todos los `bind -x` se asignan una sola vez a
  secuencias privadas bajo `\C-x\C-]`, y las teclas visibles (imprimibles,
  Backspace, Enter, Up/Down, Ctrl-P/Ctrl-N, Escape, Ctrl-G, Tab) son macros
  que se expanden a esas secuencias. Así se evitan tres problemas:
  `bind-tty-special-chars` reasigna en cada prompt un Backspace hecho con
  `bind -x`, Bash 5.0 y anteriores no ejecutan un `bind -x` asignado a un
  Escape aislado, y Bash 5.1 pierde los comandos `bind -x` cuando uno se
  reasigna con el shell en marcha. Por eso no se modifican
  `bind-tty-special-chars` ni `keyseq-timeout`.
- **Macros de dos pasos**: un `bind -x` no puede ejecutar comandos de Readline
  como `accept-line`. Enter, Up y Down se asignan a una macro de dos
  secuencias privadas: la primera ejecuta un manejador que decide y reasigna
  la segunda a `accept-line`, al comando de historial nativo o a
  `redraw-current-line` (inofensivo). Enter con un elemento resaltado lo
  acepta y la segunda mitad solo redibuja; sin elemento resaltado, el
  manejador borra la lista y la segunda mitad ejecuta `accept-line`, así que
  la salida empieza justo bajo el prompt.
- **Historial nativo**: al evaluar el script se guardan los comandos que
  tenían `\e[A` y `\e[B` (por ejemplo `history-search-backward` desde
  `~/.inputrc`; si no, `previous-history`/`next-history`). Con la lista oculta
  o vacía, Up/Down los ejecutan, así que funcionan los comandos de la sesión
  actual aunque aún no estén en `$HISTFILE`.
- **Tab**: solo se reasigna mientras hay un elemento resaltado y después se
  restaura su asignación previa (normalmente `complete`).
- **Edición nativa**: Ctrl-W, Ctrl-U, Ctrl-K, Alt-D, Alt-Backspace y Delete
  siguen ejecutando su comando de Readline, envuelto entre un manejador
  anterior y otro posterior que actualiza la lista. Los cambios hechos por
  otros comandos nativos (pegar, *yank*, deshacer) se detectan comparando
  `READLINE_LINE` con el último valor conocido. Con `convert-meta`
  desactivado, los bytes UTF-8 iniciales y de continuación se asignan a macros
  alrededor de `self-insert`.
- **Pegado**: el *bracketed paste* lo inserta el propio Readline (sin un
  proceso por carácter); antes se oculta la lista, que reaparece con la
  siguiente tecla. Si hay más teclas esperando (`read -t 0`), se omite la
  búsqueda y solo la última tecla de la ráfaga ejecuta el binario.
- **Renderizado y final de la terminal**: mientras se ejecuta un manejador,
  Readline deja el cursor en la columna 0 de la primera fila de la línea. El
  adaptador borra lo que hay debajo (`\e[J`), baja tantas filas como ocupan el
  prompt y la línea con saltos de línea reales (para que la terminal se
  desplace si el prompt está abajo), escribe la lista y vuelve a subir. Las
  filas se calculan con el ancho de la última línea del prompt (`${PS1@P}`,
  sin contar las regiones `\[...\]`, una vez por prompt), las líneas
  multilínea o ajustadas y los `$LINES`/`$COLUMNS` actuales, así que un
  cambio de tamaño se respeta en el siguiente dibujado. La lista se limita a
  las filas disponibles, cada sugerencia se recorta al ancho de la terminal y
  los caracteres de control se sustituyen por `?`.
- **`PROMPT_COMMAND`**: `__rrsreadline_prompt_reset` se antepone una sola vez,
  tanto si `PROMPT_COMMAND` es una cadena como si es un array (Bash 5.1+).
  Borra las filas que quedaron si la línea terminó sin Enter (Ctrl-C),
  reinicia el estado y conserva `$?` para los comandos siguientes. No se
  instala ninguna trampa `DEBUG`.
- Ctrl-G oculta la lista y después ejecuta su comando previo (`abort`).
- Las asignaciones se hacen en el keymap actual (normalmente `emacs`); el modo
  de comandos de vi no está contemplado.

## Estrategia de pruebas

- **Pruebas unitarias** en cada módulo: configuración (tolerancia, XDG,
  precedencia del historial), formatos de historial, coincidencias y el
  contenido de los scripts generados (hooks, ausencia de trampa `DEBUG`,
  encadenado de `PROMPT_COMMAND`, `--history-file` y `--`).
- **Pruebas del binario** (`tests/cli.rs`): ejecutan `suggest` y `doctor`
  contra historiales y configuraciones temporales para fijar el contrato
  (códigos de salida, *metafy*, marcas de tiempo, multilínea, precedencia).
- **Pruebas de integración PTY** (`tests/zsh_integration.rs`,
  `tests/bash_integration.rs`): el arnés de `tests/common/mod.rs` arranca un
  shell real con `forkpty`, un `HOME` desechable, un entorno sin variables del
  usuario (`HISTFILE`, `XDG_*`, `PROMPT_COMMAND`, ...), un locale UTF-8 y un
  tamaño de ventana configurable. Las esperas sondean la salida hasta un
  tiempo límite en lugar de usar pausas fijas.
- **Pantalla renderizada**: cada byte se pasa también al emulador `vt100`, y
  las aserciones comprueban lo que vería el usuario: que no quedan filas de
  sugerencias tras aceptar, que la salida de un comando ocupa la fila
  siguiente al prompt, que Ctrl-C/Ctrl-G/Enter vacío no dejan la lista, que
  la lista cabe al final de una terminal pequeña, etc. Un binario envoltorio
  cuenta las llamadas para comprobar la caché y las ráfagas de teclas.
- **CI**: las pruebas se ejecutan en Ubuntu y macOS (con Bash de Homebrew),
  además de la MSRV (1.88), `cargo-deny` y la compilación de los cuatro
  objetivos de release (macOS x86_64/arm64; Linux x86_64/aarch64 con musl
  estático, verificado con `file`).

## Windows

Windows no es un objetivo inmediato: PSReadLine ya ofrece una solución nativa
de historial y predicción. El núcleo sigue sin dependencias de Windows para
que una futura integración propia siga siendo posible.

## Decisiones pendientes

- Representar comandos multilínea en el protocolo (hoy se omiten).
- Búsqueda fuzzy opcional.
- Caché del historial en el binario, invalidada por `mtime`: hoy cada llamada
  a `suggest` lee y analiza el archivo completo.
- Sanear caracteres de control en la salida de `suggest` (hoy solo el
  adaptador de Bash los sustituye al dibujar).
- Ancho de visualización: Bash cuenta caracteres, no columnas, así que los
  caracteres anchos de Asia oriental pueden descuadrar el recorte; Zsh no
  recorta las sugerencias largas.
- Modo de comandos de vi en Bash.
- Versión mínima de Bash: el adaptador necesita 4.4, pero ni el script
  generado ni el instalador (que solo exige Bash 4) lo comprueban.
- Diseño del adaptador de Fish.
