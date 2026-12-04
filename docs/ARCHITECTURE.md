# Arquitectura

rRsReadLine se divide en tres piezas:

1. Un **núcleo** en Rust independiente del shell (`src/config.rs`,
   `src/history.rs`, `src/matching.rs`, `src/display.rs`).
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
- Claves: `matching` (`prefix`, `contains` o `fuzzy`), `max_suggestions` (10
  por defecto), `case_sensitive` (falso por defecto) e `history_file`.
- Resuelve el archivo de historial con esta precedencia: `history_file`
  explícito en la configuración, después `--history-file` (el `$HISTFILE` del
  shell) y por último el valor predeterminado del shell: `~/.zsh_history`,
  `~/.bash_history` o, para Fish, `$XDG_DATA_HOME/fish/fish_history` (si
  `XDG_DATA_HOME` no está definido o es relativo,
  `~/.local/share/fish/fish_history`). Se expande un `~` inicial.

### Historial (`src/history.rs`)

El historial se lee como bytes y se decodifica entrada por entrada según un
`HistoryFormat` explícito, así que una línea con UTF-8 inválido no impide usar
el resto del archivo.

- **Zsh**: como `readhistline`, separa las líneas en cada byte `\n` del
  archivo y deshace el *metafy* de cada línea (el byte Meta `0x83` indica que
  el siguiente byte está combinado con `0x20` mediante XOR; un Meta suelto al
  final de una línea se descarta). Después une los comandos multilínea, que
  Zsh guarda con una barra invertida al final de cada línea salvo la última,
  en una sola entrada con `\n`. Acepta líneas `: <inicio>:<duración>;comando`
  (`EXTENDED_HISTORY`) y líneas simples.
- **Bash**: si la primera línea es una marca de tiempo de `HISTTIMEFORMAT`
  (`#` seguido solo de dígitos), cada entrada son todas las líneas hasta la
  siguiente marca, unidas con `\n` y sin líneas vacías al principio ni al
  final; así se conservan los comandos multilínea que Bash guarda con
  `shopt -s cmdhist lithist` (y los here-documents). Como el propio Bash, que
  también lo decide por la primera línea, cualquier otro archivo se lee con
  una entrada por línea y se omiten las marcas de tiempo: sin ellas no se
  distinguen las líneas de un comando multilínea de comandos separados.
- **Fish**: registros con formato parecido a YAML: `- cmd: <comando>` seguido
  de campos sangrados (`  when: <marca>`, `  paths:` y su lista). Solo las
  líneas `- cmd:` inician un registro (el espacio tras los dos puntos es
  opcional, como en el lector de Fish); el resto de líneas, incluidas las mal
  formadas, se ignoran. En el comando, `\n` es un salto de línea y `\\` una
  barra invertida; cualquier otra barra invertida se conserva.
- Las entradas que siguen sin ser UTF-8 válido se omiten y se cuentan (no se
  muestran con U+FFFD); las vacías se descartan.

Hay dos lectores con las mismas reglas. `History::parse`/`load_file` leen el
archivo completo, de la entrada más antigua a la más reciente; es la
implementación de referencia y la usa `doctor`. `scan_file_newest_first`
lee el archivo **hacia atrás** en bloques (64 KiB, duplicando hasta 4 MiB) y
entrega las entradas de la más reciente a la más antigua a una función que
puede pedir parar, así que `suggest` deja de leer en cuanto tiene suficientes
sugerencias. Las entradas de una sola línea sin bytes Meta se entregan sin
copiarlas. Las líneas de continuación de Zsh se reconocen mirando solo el
final de la línea anterior: una racha de bytes Meta siempre empieza en un
límite de par (cualquier otro byte, incluido `\n`, cierra un par), así que su
paridad indica cómo se decodifican los bytes siguientes. Las pruebas comparan
ambos lectores sobre miles de historiales aleatorios y con bloques de 1, 2, 3,
5, 8 y 64 bytes.

El núcleo solo **lee** el historial; nunca lo modifica. El shell sigue siendo
el dueño de su archivo de historial.

### Coincidencias (`src/matching.rs`)

`Matcher::collector` recibe las entradas de la más reciente a la más antigua.
En todos los modos elimina duplicados, aplica `max_suggestions` después de
deduplicar, nunca devuelve una entrada igual a la consulta (aceptarla no
cambiaría nada) y respeta `case_sensitive`. Un filtro opcional descarta
entradas que el formato de salida no puede representar antes de contarlas.

- **`prefix` y `contains`**: devuelven, de la más reciente a la más antigua,
  las entradas que empiezan por la consulta o la contienen. El recolector se
  llena con `max_suggestions` coincidencias distintas y pide parar, así que
  solo se lee el final del historial. Sin distinguir mayúsculas, el resultado
  es el de comparar con `to_lowercase()`, pero con una consulta ASCII se
  compara byte a byte sin reservar memoria: solo los caracteres ASCII, U+0130
  (`İ`) y U+212A (signo Kelvin) tienen minúsculas con caracteres ASCII (una
  prueba recorre todo Unicode para comprobarlo), y solo esos dos casos usan
  la ruta lenta.
- **`fuzzy`**: los caracteres de la consulta (espacios incluidos) deben
  aparecer en orden en la entrada. Una programación dinámica
  (`O(longitud × consulta)`, al estilo de fzf) busca la mejor alineación:
  16 puntos por carácter, +12 al inicio del comando, +10 tras un espacio, +8
  tras puntuación ASCII (`/`, `-`, `.`, ...), +6 en un cambio camelCase o
  letra-dígito y +6 por cada carácter consecutivo; cada hueco entre dos
  coincidencias resta 3 por el primer carácter saltado y 1 por cada uno más
  (lo anterior a la primera coincidencia y lo posterior a la última no
  penaliza). La puntuación final es esa calidad menos `3 × ⌊log2(rango + 1)⌋`,
  donde el rango es el número de coincidencias distintas más recientes; los
  empates favorecen la más reciente. Sin distinguir mayúsculas, cada carácter
  se compara por el primer carácter de su minúscula. Este modo tiene que ver
  todo el historial, pero evita casi todo el trabajo: un filtro de
  subsecuencia byte a byte descarta la mayoría de entradas, los duplicados se
  detectan con un conjunto de cadenas contiguas en un solo búfer, y en cuanto
  hay `max_suggestions` candidatas se omite la programación dinámica de toda
  entrada cuya puntuación máxima posible (según la longitud de la consulta)
  menos su penalización por antigüedad no supere a la peor candidata. Una
  prueba compara el resultado con una clasificación de referencia sin podas.

### Visualización (`src/display.rs`)

`display::render(comando, N, utf8)` devuelve una sola línea apta para la
terminal: un salto de línea se convierte en ` ↵ ` (` \n ` si el locale no es
UTF-8), un tabulador en un espacio y cualquier otro carácter de control (C0,
DEL y C1) en `?`. Después la recorta a `N` columnas con anchos reales
(crate `unicode-width`: los caracteres anchos o de ancho completo de Asia
oriental ocupan 2 columnas; las marcas combinantes y otros caracteres de
ancho cero, 0; los de ancho ambiguo, 1) y, si recorta, termina en `…` (`...`
fuera de UTF-8; si `N` es menor que 3, tantos puntos como quepan). Nunca parte
un carácter ancho y mantiene las marcas combinantes con su carácter base. Como
las terminales no coinciden con algunas secuencias (emoji unidos con U+200D,
un carácter seguido del selector de variación U+FE0F), se considera que el
texto cabe solo si caben tanto la suma por carácter como el ancho de la
cadena por secuencias: el resultado nunca excede `N` con ninguna de las dos
medidas.

## Contrato de línea de comandos

```sh
rrsreadline init <zsh|bash>
rrsreadline suggest [--shell zsh|bash|fish] [--history-file PATH] [--null] [--display-width N] [--] <consulta...>
rrsreadline doctor [--shell zsh|bash|fish] [--history-file PATH]
rrsreadline --version | --help
```

`suggest` es el protocolo entre los adaptadores y el binario (versión 2,
compatible con la anterior):

- Las opciones pueden ir en cualquier orden (también como `--opción=valor`)
  antes de la consulta; `--` termina las opciones y el resto de argumentos,
  unidos con un espacio, forman la consulta. `suggest <consulta>` y
  `suggest --shell bash <consulta>` siguen funcionando. Sin `--shell`, se usa
  el formato de Zsh.
- `--history-file` recibe el `$HISTFILE` del shell; un valor vacío equivale a
  no indicarlo. Los adaptadores siempre lo pasan y siempre terminan las
  opciones con `--`.
- **Registros.** Cada sugerencia es un registro. El orden es de la más
  reciente a la más antigua (`prefix`, `contains`) o de mejor a peor
  (`fuzzy`). Una consulta vacía no imprime nada.
  - Sin `--null` (modo de líneas): cada registro termina en `\n`. Las
    entradas multilínea **no** se imprimen.
  - Con `--null`: cada registro termina en un byte NUL en lugar de `\n`, y
    las entradas multilínea **sí** se imprimen (el comando tal cual, con
    saltos de línea reales).
  - Sin `--display-width`, el registro es el comando. Con
    `--display-width N` (entero `N ≥ 1`, combinable con `--null`), el
    registro es `<comando>`, el byte `0x1F` (separador de unidad ASCII) y
    `<visualización>`: la representación de una línea descrita en
    [Visualización](#visualización-srcdisplayrs), de como máximo `N`
    columnas. El locale es UTF-8 si la primera variable no vacía entre
    `LC_ALL`, `LC_CTYPE` y `LANG` contiene `UTF-8` o `utf8` (la misma regla
    que `doctor`).
  - `<comando>` nunca se modifica: es lo que el adaptador inserta en la línea.
  - Las entradas que contienen NUL o `0x1F` nunca se imprimen (en ningún
    modo), y sin `--null` tampoco las que contienen `\n`. Se descartan antes
    de aplicar `max_suggestions`.
  - Sin `--null` ni `--display-width`, la salida es la misma que en la
    versión 1 (salvo las entradas con NUL o `0x1F`, que antes se imprimían y
    rompían el registro).
- Si el archivo de historial no existe, no imprime nada y termina con código 0
  (se ejecuta en cada pulsación, así que no debe llenar stderr). Un error de
  uso (por ejemplo, un shell desconocido, `--display-width 0` o `--null` en
  `doctor`) termina con código 2; cualquier otro error se informa en stderr
  con código 1. Los adaptadores descartan stderr para no corromper el prompt;
  `doctor` es la herramienta de diagnóstico.

Ejemplo: si la única coincidencia es el comando de tres líneas `for i in 1 2;
do` / `  echo $i` / `done`, `suggest --null --display-width 20 -- for` escribe
lo siguiente en un locale UTF-8 (`⏎` es un salto de línea real, `␟` el byte
`0x1F` y `␀` el byte NUL):

```text
for i in 1 2; do⏎  echo $i⏎done␟for i in 1 2; do ↵ …␀
```

Sin `--null`, la misma llamada no imprime nada (la entrada es multilínea);
con `git status` en el historial, `suggest --display-width 6 -- git` escribe
`git status␟git s…⏎`.

`doctor` muestra la versión, el shell (de `--shell`, de `$SHELL` o Zsh por
defecto; reconoce `zsh`, `bash` y `fish`), la ruta de configuración y si
existe y se pudo interpretar, las advertencias, la configuración efectiva, el
historial resuelto con su origen y número de entradas (y cuántas son
multilínea, que solo se listan con `--null`, o UTF-8 inválido) y si el locale
(`LC_ALL`, `LC_CTYPE`, `LANG`) parece UTF-8. Termina con código 1 si encuentra
errores (por ejemplo, un historial inexistente o una configuración que no se
puede interpretar).

`init bash` lee la configuración para fijar en el script el número máximo de
filas de la lista (`max_suggestions`); `init zsh` no depende de ella. `init
fish` todavía no existe (termina con código 2), aunque `suggest` y `doctor`
ya leen el historial de Fish.

### Rendimiento

`suggest` se ejecuta en cada pulsación. Medido con un binario de release en
un Apple M1 Max sobre historiales sintéticos de Zsh (`EXTENDED_HISTORY`,
multilínea y bytes Meta), incluido el arranque del proceso (unos 3 ms): con
`prefix` o `contains` y una consulta frecuente, la lectura hacia atrás para en
cuanto tiene `max_suggestions` resultados y tarda unos 3 ms con 10 mil, 100
mil o 1 millón de líneas. El peor caso (ninguna coincidencia, hay que leer
todo) tarda unos 10-13 ms con 100 mil líneas, y `fuzzy`, que siempre lee
todo, entre 13 y 16 ms con 100 mil líneas. Antes, cualquier consulta tardaba
unos 18-23 ms con 100 mil líneas y 145-190 ms con un millón.

No hay caché en disco: el modo habitual ya no depende del tamaño del
historial, y una caché invalidada por `mtime` y tamaño se invalidaría tras
cada comando con `INC_APPEND_HISTORY`/`SHARE_HISTORY` de Zsh o `history -a` en
Bash, así que la primera consulta de cada línea pagaría la lectura completa
más la escritura de la caché, a cambio de unos pocos milisegundos en el resto
y de gestionar archivos obsoletos, corruptos o compartidos entre shells.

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
  precedencia del historial), formatos de historial (incluida la equivalencia
  entre la lectura hacia atrás y la de referencia sobre historiales
  aleatorios), coincidencias (órdenes esperados de `fuzzy`, la programación
  dinámica frente a una búsqueda exhaustiva, la poda frente a una
  clasificación de referencia), anchos y recortes de la visualización (ASCII,
  `ñ`, marcas combinantes, `漢字`, emoji, caracteres de control) y el
  contenido de los scripts generados (hooks, ausencia de trampa `DEBUG`,
  encadenado de `PROMPT_COMMAND`, `--history-file` y `--`).
- **Pruebas del binario** (`tests/cli.rs`): ejecutan `suggest` y `doctor`
  contra historiales y configuraciones temporales para fijar el contrato
  (códigos de salida, *metafy*, marcas de tiempo, multilínea, `--null`,
  `--display-width`, locales no UTF-8, Fish, precedencia, compatibilidad de
  las formas antiguas y un historial de 40 000 entradas leído en bloques).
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

- Adoptar el protocolo v2 en los adaptadores: `--null` para ofrecer comandos
  multilínea y `--display-width` para dibujar con anchos reales (hoy Bash
  cuenta caracteres, no columnas, y sustituye él mismo los caracteres de
  control; Zsh no recorta las sugerencias largas).
- Modo de comandos de vi en Bash.
- Adaptador de Fish (`init fish`).
