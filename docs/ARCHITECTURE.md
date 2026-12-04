# Arquitectura

rRsReadLine se divide en tres piezas:

1. Un **núcleo** en Rust independiente del shell (`src/config.rs`,
   `src/history.rs`, `src/matching.rs`, `src/display.rs`).
2. Un **binario** (`src/bin/rrsreadline.rs`) con un contrato de línea de
   comandos sencillo: `init`, `suggest` y `doctor`.
3. **Adaptadores** por shell (`src/shell/zsh.rs`, `src/shell/bash.rs`,
   `src/shell/fish.rs`) que generan un script con
   `rrsreadline init <zsh|bash|fish>`. El script incluye la ruta absoluta del
   binario que lo generó.

El binario no guarda estado entre llamadas (ni en memoria ni en disco): cada
adaptador es responsable de la navegación, la selección, el dibujado y las
teclas, y llama a `rrsreadline suggest` cuando cambia el texto anterior al
cursor. El binario sí se encarga de todo lo que depende del texto: buscar en
el historial, ordenar, y convertir cada comando en una fila segura para la
terminal y recortada a su ancho.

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
- **Zsh, líneas en UTF-8 sin *metafy***: otras herramientas pueden añadir
  texto UTF-8 normal a `$HISTFILE`, y ese texto puede contener el byte `0x83`
  (`テ` es `e3 83 86`). Si deshacer el *metafy* de una línea produce UTF-8
  inválido pero los bytes originales son UTF-8 válido, la línea se conserva
  tal cual. Las líneas que escribió Zsh (con *metafy* y válidas) no cambian.
  Las dos implementaciones de lectura aplican esta regla igual, también para
  las líneas de continuación.
- **Bash**: si la primera línea es una marca de tiempo de `HISTTIMEFORMAT`
  (`#` seguido solo de dígitos), cada entrada son todas las líneas hasta la
  siguiente marca, unidas con `\n` y sin líneas vacías al principio ni al
  final (Bash omite las líneas vacías tras una marca y escribe una línea vacía
  después de un *here-document*); las líneas vacías intermedias se conservan.
  Así se recuperan los comandos multilínea que Bash guarda con
  `shopt -s cmdhist lithist` (y los *here-documents*). Cada entrada se valida
  como UTF-8 entera.
  - **Regla de la primera línea**: como el propio Bash
    (`read_history_range` comprueba `HIST_TIMESTAMP_START` solo al principio
    del búfer), el modo se decide por la primera línea. Un archivo que empieza
    con líneas simples y gana marcas después se lee con una entrada por línea,
    igual que lo recarga Bash con `history -r`. Decidirlo por la primera línea
    también permite que el lector hacia atrás lo sepa con una lectura pequeña
    al principio del archivo (de 64 bytes en 64 bytes, normalmente una sola),
    en lugar de depender del bloque más reciente o de leer todo el archivo.
  - **Marca de tiempo**: `#` seguido solo de dígitos hasta el final de la
    línea, que es exactamente lo que escribe Bash (`#%lu`). Bash es más
    permisivo (solo mira el carácter tras `#`); exigir solo dígitos mantiene
    dentro del comando líneas como `#1st step`. Una línea de un comando que
    sea exactamente `#<dígitos>` sigue partiendo la entrada, como en Bash.
  - Cualquier otro archivo se lee con una entrada por línea y se omiten las
    marcas de tiempo: sin ellas no se distinguen las líneas de un comando
    multilínea de comandos separados. Sin `lithist`, Bash ya guarda el comando
    en una línea unida con `;`.
- **Fish**: registros con formato parecido a YAML: `- cmd: <comando>` seguido
  de campos sangrados (`  when: <marca>`, `  paths:` y su lista). Solo las
  líneas `- cmd:` inician un registro (el espacio tras los dos puntos es
  opcional, como en el lector de Fish); el resto de líneas, incluidas las mal
  formadas, se ignoran. En el comando, `\n` es un salto de línea y `\\` una
  barra invertida; cualquier otra barra invertida se conserva. Como cada
  comando ocupa una sola línea del archivo, los comandos multilínea siempre
  son una entrada.
- Las entradas que siguen sin ser UTF-8 válido se omiten y se cuentan (no se
  muestran con U+FFFD); las vacías se descartan.

Hay dos lectores con las mismas reglas. `History::parse`/`load_file` leen el
archivo completo, de la entrada más antigua a la más reciente; es la
implementación de referencia y la usa `doctor`. `scan_file_newest_first`
lee el archivo **hacia atrás** en bloques (64 KiB, duplicando hasta 4 MiB) y
entrega las entradas de la más reciente a la más antigua a una función que
puede pedir parar, así que `suggest` deja de leer en cuanto tiene suficientes
sugerencias (**salida anticipada**). Las entradas de una sola línea sin bytes
Meta se entregan sin copiarlas, y la búsqueda del salto de línea examina ocho
bytes a la vez y detecta los bytes Meta en la misma pasada. Las líneas de
continuación de Zsh se reconocen mirando solo el final de la línea anterior:
una racha de bytes Meta siempre empieza en un límite de par (cualquier otro
byte, incluido `\n`, cierra un par), así que su paridad indica cómo se
decodifican los bytes siguientes. En un historial de Bash con marcas de
tiempo, el lector retrocede hasta la marca anterior y entrega la entrada como
un trozo del bloque, porque sus líneas son contiguas; si le faltan bytes, pide
más y vuelve a empezar, como en Zsh. Las pruebas comparan ambos lectores sobre
miles de historiales aleatorios (también de Bash con marcas partidas entre
bloques, líneas vacías, `\r` y UTF-8 inválido) con bloques de 1, 2, 3, 5, 8 y
64 bytes y de 1 MiB, y comprueban que encontrar la entrada más reciente solo
lee la primera línea y el último bloque.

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
rrsreadline init <zsh|bash|fish>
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
  uso (por ejemplo, un shell desconocido, `--display-width` que no sea un
  entero `≥ 1` como `0`, `+3` o `1.5`, `--null=…`, o `--null`/`--display-width`
  en `doctor`) termina con código 2; cualquier otro error se informa en stderr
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

Los scripts que genera `init` no dependen de la configuración: el número de
filas y el modo de búsqueda los decide `suggest` en cada consulta, así que un
cambio en `config.toml` se aplica sin volver a evaluar la integración.
(`init bash` todavía carga la configuración, aunque ya no la usa.)

Todas las salidas (`init`, `suggest`, `doctor`, `--help`, `--version`) se
escriben con una función que trata un `stdout` cerrado (`BrokenPipe`) como
éxito: `rrsreadline doctor | head -1` ya no termina con un pánico. `doctor`
reúne su informe y lo escribe de una vez, y mantiene su código de salida.

### Rendimiento

`suggest` se ejecuta en cada pulsación. Medidas de la PR #10 con un binario de
release en un Apple M1 Max: media de 20 ejecuciones tras 3 de calentamiento,
incluido el arranque del proceso (unos 3,0 ms con un historial inexistente).
Los historiales son sintéticos de Zsh (`EXTENDED_HISTORY`, texto CJK con
*metafy* y una entrada multilínea cada 500 líneas; 10 mil líneas = 0,4 MB,
100 mil = 4,4 MB, 1 millón = 44 MB). `git` coincide muy a menudo;
"rara" es `kubectl get pods staging`, un prefijo completo poco frecuente
(`kgps` en `fuzzy`); "sin coincidencia" (`zzz-no-match`) obliga a leer todo
el archivo. "Antes" es la versión anterior a la lectura hacia atrás; `fuzzy`
no existía. Tiempos en ms:

| modo | líneas | `git` antes | `git` después | rara antes | rara después | sin coincidencia antes | sin coincidencia después |
|---|---:|---:|---:|---:|---:|---:|---:|
| prefix | 10 mil | 5,2 | 4,6 | 5,1 | 4,1 | 5,1 | 4,0 |
| prefix | 100 mil | 17,8 | **3,3** | 22,6 | 10,8 | 22,8 | 10,5 |
| prefix | 1 millón | 145,5 | **3,3** | 186,6 | 71,4 | 187,7 | 70,9 |
| contains | 10 mil | 4,8 | 3,4 | 5,1 | 4,6 | 5,5 | 4,6 |
| contains | 100 mil | 18,0 | **3,6** | 23,1 | 12,1 | 23,5 | 12,6 |
| contains | 1 millón | 145,7 | **3,2** | 191,9 | 86,3 | 193,0 | 86,3 |
| fuzzy | 10 mil | — | 5,1 | — | 4,4 | — | 4,2 |
| fuzzy | 100 mil | — | 15,8 | — | 14,8 | — | 13,5 |
| fuzzy | 1 millón | — | 124,9 | — | 108,8 | — | 93,9 |

Con `prefix` o `contains` y una consulta frecuente, la lectura hacia atrás
para en cuanto tiene `max_suggestions` resultados, así que el tiempo es el
del arranque del proceso sea cual sea el tamaño del historial. `fuzzy`
siempre lee todo el historial; la primera versión, sin el filtro de
subsecuencia, el conjunto de duplicados en un búfer y la poda, tardaba
32,7 / 21,9 / 18,0 ms con 100 mil líneas.

**Sin caché en disco** (decisión tomada): el modo habitual ya no depende del
tamaño del historial (unos 3 ms, el mínimo del proceso, incluso con un
millón de líneas), y `fuzzy` con 100 mil líneas queda en 13,5-15,8 ms, unos
10,5-13 ms de trabajo sobre el arranque, dentro de la referencia de 15 ms.
Una caché invalidada por `mtime` y tamaño se invalidaría tras cada comando con
`INC_APPEND_HISTORY`/`SHARE_HISTORY` de Zsh, `history -a` en Bash o en Fish
(que escribe el historial tras cada comando), así que la primera consulta de
cada línea pagaría la lectura completa más la escritura de la caché, a cambio
de unos pocos milisegundos en el resto de pulsaciones y de gestionar archivos
obsoletos, corruptos o escritos a la vez por varios shells. Lo que queda por
línea es sobre todo validar UTF-8 y buscar saltos de línea; validar en bloque
no sirve con los archivos de Zsh (los bytes con *metafy* no son UTF-8) y
saltarse la validación por línea requeriría `unsafe`, que este crate no usa.
Los adaptadores sí guardan en memoria, durante un prompt, las sugerencias de
la consulta actual.

## Adaptadores (`src/shell/`)

Los tres adaptadores implementan el mismo modelo de interacción: la lista
aparece al escribir; Up/Down resaltan; Enter o Tab sobre un elemento resaltado
lo aceptan en la línea sin ejecutarlo y ocultan la lista hasta que la línea se
edita; ejecutar, Ctrl-C, Ctrl-G o un Enter vacío borran la lista antes de que
aparezca cualquier salida; Escape oculta la lista y devuelve Up/Down al
historial nativo. Todos usan `❯` como marcador si el locale es UTF-8 y `>` en
caso contrario.

Los tres usan el protocolo v2 de la misma forma:

```sh
rrsreadline suggest --shell <shell> --history-file <archivo> --null --display-width W -- <consulta>
```

- `W = COLUMNS - 3` (al menos 1): dos columnas para el marcador y la última
  columna libre, para que ninguna fila haga que la terminal salte de línea.
- Los registros se separan por NUL y los campos por `0x1F`. La lista dibuja el
  campo de visualización, que el binario ya recortó con anchos reales y en el
  que ya sustituyó los saltos de línea y los caracteres de control; aceptar
  inserta el comando completo, que puede ocupar varias líneas. Ningún
  adaptador recorta ni sanea texto por su cuenta.
- El número de filas es el número de registros (el binario aplica
  `max_suggestions`), limitado a las filas que quedan debajo del prompt y de
  la línea. La lista se desplaza para que el elemento resaltado siga visible.
- Las sugerencias se guardan por consulta y ancho: moverse por la lista no
  vuelve a ejecutar el binario, y tras un cambio de tamaño la siguiente tecla
  pide la misma consulta para el nuevo ancho.

### Zsh (`src/shell/zsh.rs`)

Requiere Zsh 5.3 o posterior; en versiones anteriores el script muestra un
error y no asigna nada.

- **Dibujado**: la lista se escribe en `POSTDISPLAY` desde el hook
  `line-pre-redraw`, así que ZLE se encarga de dibujarla y redibujarla. Cada
  fila es `marcador + visualización`, así que nunca ocupa más de una línea de
  la terminal. El adaptador solo borra `POSTDISPLAY` cuando contiene lo que él
  mismo escribió.
- **Filas disponibles**: `LINES` menos las filas de `PS1` (con sus secuencias
  `%` expandidas y sin las de color) y de `BUFFER`, al menos 1. Con
  `PROMPT_SUBST`, el texto `$(...)` sin expandir cuenta como si se imprimiera,
  así que la estimación puede quedarse corta en terminales muy pequeñas.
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
- **Estado**: el elemento resaltado, el desplazamiento de la lista, la lista
  oculta por Escape/F2 o por el historial nativo (hasta que cambia el texto
  anterior al cursor) y la lista suprimida tras aceptar o ejecutar (hasta que
  cambia `BUFFER`). En `vicmd` la lista se oculta.
- **Caché por consulta**: las sugerencias se guardan junto con la consulta y
  el ancho que las produjeron y se invalidan en cada `line-init`; navegar,
  alternar con F2 o redibujar no vuelve a ejecutar el binario. ZLE no avisa de
  un cambio de tamaño, así que la lista se adapta al nuevo ancho con la
  siguiente tecla.
- **Comandos multilínea**: aceptar uno pone el comando real, con saltos de
  línea, en `BUFFER`; Enter lo ejecuta como cualquier otra línea.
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
Bash 3.2 de macOS no sirve y el script muestra un aviso sin cambiar nada.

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
- **Keymaps y modo vi**: todo se asigna en `emacs` y en `vi-insert`, así que
  `set -o vi` funciona antes o después de evaluar el script. El manejador sabe
  desde qué keymap se le llamó por `[[ -o vi ]]`. En `vi-insert`, Escape oculta
  la lista y después ejecuta su propia asignación (`vi-movement-mode`; Bash 5.2
  la lista como `"\e\000"`, lo que también se contempla). `vi-command` no se
  toca, así que `k`/`j` y Up/Down usan allí el historial nativo. Ctrl-P/Ctrl-N
  solo se toman donde ejecutan `previous-history`/`next-history` (en
  `vi-insert` siguen con `menu-complete`). La restauración de Tab, el
  historial nativo de Up/Down y las secuencias privadas se guardan por keymap.
  Como el adaptador inserta el texto escrito en modo de inserción, el comando
  `.` de vi no lo repite.
- **Historial nativo**: al evaluar el script se guardan los comandos que
  tenían `\e[A` y `\e[B` en cada keymap (por ejemplo
  `history-search-backward` desde `~/.inputrc`; si no,
  `previous-history`/`next-history`). Con la lista oculta o vacía, Up/Down los
  ejecutan, así que funcionan los comandos de la sesión actual aunque aún no
  estén en `$HISTFILE`.
- **Vista previa**: Up/Down ponen el comando resaltado en `READLINE_LINE`;
  escribir o Backspace vuelven al texto original antes de editarlo. Un
  comando multilínea se muestra en varias filas (Readline empieza cada línea
  de `READLINE_LINE` en una fila nueva) y Enter lo ejecuta.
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
- **Dibujado y final de la terminal**: mientras se ejecuta un manejador,
  Readline deja el cursor en la columna 0 de la primera fila de la línea. El
  adaptador borra lo que hay debajo (`\e[J`), baja tantas filas como ocupan el
  prompt y la línea con saltos de línea reales (para que la terminal se
  desplace si el prompt está abajo), escribe la lista y vuelve a subir. Las
  filas se calculan con el ancho de la última línea del prompt (`${PS1@P}`,
  sin contar las regiones `\[...\]`, una vez por prompt), las líneas de
  `READLINE_LINE` y los `$LINES`/`$COLUMNS` actuales. El ancho del prompt y de
  la línea se estima sin un proceso externo: el ASCII es exacto, y el texto no
  ASCII suma la mitad de sus bytes UTF-8 extra, para no quedarse corto con los
  caracteres anchos de Asia oriental (3 o 4 bytes, 2 columnas); si puede
  haberlos, se cuenta una columna menos por fila, porque Readline pasa a la
  fila siguiente un carácter ancho que no cabe al final.
- **Filas dinámicas**: la lista tiene una fila por registro devuelto, así que
  un cambio de `max_suggestions` se aplica en la siguiente búsqueda sin volver
  a evaluar el script. Si `COLUMNS` cambió desde la última búsqueda (Readline
  lo actualiza con `SIGWINCH`), el siguiente dibujado vuelve a pedir la misma
  consulta para el nuevo ancho.
- **`PROMPT_COMMAND`**: `__rrsreadline_prompt_reset` se antepone una sola vez,
  tanto si `PROMPT_COMMAND` es una cadena como si es un array (Bash 5.1+).
  Borra las filas que quedaron si la línea terminó sin Enter (Ctrl-C),
  reinicia el estado y conserva `$?` para los comandos siguientes. No se
  instala ninguna trampa `DEBUG`.
- Ctrl-G oculta la lista y después ejecuta su comando previo (`abort`).

### Fish (`src/shell/fish.rs`)

Requiere fish 4.0 o posterior. En fish 3.x, `commandline -f` dentro de una
función solo encola la acción, lo que rompe las alternativas nativas, así que
el script muestra un mensaje, elimina sus manejadores y no cambia nada. Se
carga con `rrsreadline init fish | source` desde `config.fish` o desde
`conf.d/` (el instalador escribe `conf.d/rrsreadline.fish`). Fish no tiene un
equivalente a `POSTDISPLAY` ni un hook que se ejecute tras cada edición, así
que el adaptador envuelve las asignaciones de teclas y dibuja la lista él
mismo.

- **Asignaciones envueltas como asignaciones de usuario**: en cada prompt,
  `_rrsreadline_install` compara la salida de `bind --preset -M <modo>` y
  `bind --user -M <modo>` con la última que vio y, si cambió (por ejemplo,
  porque fish cargó sus asignaciones antes del primer prompt, se cambió de
  estilo o se añadió una asignación), vuelve a envolverlas. El modo es
  `default`, o `insert` con `fish_vi_key_bindings` o
  `fish_hybrid_key_bindings`. La salida de `bind` (que recrea cada
  asignación, a veces con guiones de varias líneas) se evalúa con `bind`
  sustituido por `_rrsreadline_wrap`, así que es el propio analizador de fish
  el que separa los argumentos. Cada tecla se vuelve a asignar como
  asignación de usuario `_rrsreadline_pre <comandos originales>
  _rrsreadline_post`. Fish 4 ejecuta los comandos de una asignación en orden y
  redibuja la línea antes de cada comando del shell, así que `pre` borra la
  lista mientras la pantalla aún coincide con la línea anterior y `post` la
  dibuja bajo la nueva. Las asignaciones predeterminadas (*presets*) nunca se
  modifican; si cambia el estilo de teclas, se restauran antes las
  asignaciones de usuario que había, y las teclas que se reasignaron después
  no se tocan. Una asignación de usuario tiene prioridad sobre el *preset* de
  la misma tecla y es la que se envuelve.
- **Funciones propias con alternativa**: Up/Down (`_rrsreadline_history`),
  Enter y cualquier tecla que ejecute `execute` (`_rrsreadline_enter`), Tab
  (`_rrsreadline_tab`) y Escape y las teclas asignadas solo a `cancel`, como
  Ctrl-G (`_rrsreadline_hide`), reciben los comandos que tenía la tecla.
  Cuando la lista no está visible o no hay elemento resaltado, los ejecutan:
  las funciones de entrada (`bind --function-names`) con `commandline -f`,
  que fish 4 ejecuta en el momento, y el resto con `eval`. Así, Up/Down
  conservan `up-or-search` o un `history-prefix-search-backward` propio, Tab
  abre el paginador de completado (que ocupa el sitio de la lista hasta que
  se cierra) y Escape cierra el paginador o cambia al modo normal de vi, donde
  la lista se oculta.
- **Dibujado con tabuladores verticales y guardar/restaurar el cursor**: el
  dibujado nunca necesita saber la columna del cursor. Primero se hace sitio
  con tabuladores verticales (`\v`), que bajan y desplazan la terminal como un
  salto de línea pero que el *driver* de la terminal no convierte en CR LF, y
  se vuelve a subir con `CSI A`; después `ESC 7` guarda el cursor, se baja
  debajo de la línea, se borra (`\e[J`), se escriben las filas y `ESC 8` lo
  restaura. Así el modelo relativo de la pantalla que tiene fish sigue siendo
  válido aunque la terminal se desplace. Las filas por debajo del cursor se
  calculan con `commandline`, `commandline --cut-at-cursor` y el ancho de la
  última línea del prompt, que se mide ejecutando `fish_mode_prompt` y
  `fish_prompt` una vez por prompt, modo y ancho (`string length --visible`).
- **Caché por consulta**: las sugerencias se guardan con la clave ancho,
  archivo de historial y consulta, y se invalidan en cada prompt; navegar no
  vuelve a ejecutar el binario.
- **Historial**: el archivo de la sesión actual,
  `$XDG_DATA_HOME/fish/<sesión>_history` (`~/.local/share` si
  `XDG_DATA_HOME` no está definido o no es absoluto), donde la sesión es
  `$fish_history` (`fish` por defecto, también si vale `default`). Fish lo
  escribe tras cada comando.
- **Limpieza**: ejecutar, Ctrl-C (envuelta como cualquier otra tecla) y un
  Enter vacío borran la lista antes de cualquier
  salida. Un manejador de `fish_preexec` y otro de `fish_prompt` borran lo que
  quede (`\e[J`) si la línea terminó de otra forma; el de `fish_prompt`
  además reinicia el estado y vuelve a comprobar las asignaciones.
- **Autosugerencias desactivadas**: `set -g fish_autosuggestion_enabled 0`.
  Fish las calcula en segundo plano y una larga pasaría a la fila donde está
  la lista, que además ya muestra el mismo historial. Quien quiera ambas
  puede volver a poner la variable a `1` después de cargar el script.
- **fish 4.0.0 a 4.0.8**: la asignación genérica (la tecla vacía, que inserta
  los caracteres sin asignación propia) entra en un bucle si ejecuta un
  comando del shell, así que en esas versiones se envuelven una a una las
  teclas ASCII imprimibles sin asignación propia, y el resto de caracteres
  actualiza la lista con la siguiente tecla.
- **fish 4.3 y anteriores**: las teclas que `bind` imprime con secuencias
  `\u`/`\U`/`\X` (caracteres de uso privado) se vuelven a leer como la
  asignación genérica, así que esas líneas no se envuelven en ninguna versión.
- **Limitaciones conocidas**: un redibujado completo del prompt (un prompt
  asíncrono o `commandline -f repaint`) borra la lista hasta la siguiente
  tecla; el *bracketed paste* lo inserta fish y la lista se actualiza con la
  siguiente tecla; las asignaciones añadidas después del último prompt no se
  envuelven hasta el prompt siguiente.

## Estrategia de pruebas

- **Pruebas unitarias** en cada módulo: configuración (tolerancia, XDG,
  precedencia del historial), formatos de historial (Zsh con *metafy* y
  líneas UTF-8 sin *metafy*, Bash con y sin marcas de tiempo y `lithist`,
  Fish, y la equivalencia entre la lectura hacia atrás y la de referencia
  sobre miles de historiales aleatorios con distintos tamaños de bloque),
  coincidencias (órdenes esperados de `fuzzy`, la programación dinámica
  frente a una búsqueda exhaustiva, la poda frente a una clasificación de
  referencia, las rutas rápidas sin distinguir mayúsculas frente a
  `to_lowercase`), anchos y recortes de la visualización (ASCII, `ñ`, marcas
  combinantes, `漢字`, emoji, caracteres de control) y el contenido de los
  scripts generados (hooks, ausencia de trampa `DEBUG`, encadenado de
  `PROMPT_COMMAND`, protocolo v2 con `--history-file` y `--`, versión mínima
  de fish, *presets* sin modificar).
- **Pruebas del binario** (`tests/cli.rs`): ejecutan `suggest` y `doctor`
  contra historiales y configuraciones temporales para fijar el contrato
  (códigos de salida, *metafy*, marcas de tiempo, multilínea, `--null`,
  `--display-width`, locales no UTF-8, entradas no representables, Fish,
  precedencia, compatibilidad de las formas antiguas, historiales de 40 000
  entradas de Zsh y de Bash con marcas de tiempo leídos en bloques, y un
  `stdout` ya cerrado).
- **Pruebas de integración PTY** (`tests/zsh_integration.rs`,
  `tests/bash_integration.rs`, `tests/fish_integration.rs`): el arnés de
  `tests/common/mod.rs` arranca un shell real con `forkpty`, un `HOME`
  desechable, un entorno sin variables del usuario (`HISTFILE`, `XDG_*`,
  `PROMPT_COMMAND`, ...), un locale UTF-8 y un tamaño de ventana
  configurable (también durante la prueba, para simular un cambio de tamaño).
  Las esperas sondean la salida hasta un tiempo límite en lugar de usar pausas
  fijas.
- **Respuestas de terminal para fish**: fish 4 consulta los atributos del
  dispositivo (DA1, `ESC [ c`) al arrancar y espera la respuesta antes de su
  primer prompt, y puede pedir la posición del cursor (CPR, `ESC [ 6 n`). El
  arnés detecta esas consultas en la salida y responde como una terminal
  real. Las pruebas de Fish se omiten sin fish 4.0+ en el `PATH`, salvo con
  `RRSREADLINE_REQUIRE_FISH=1` (como en CI); `RRSREADLINE_TEST_FISH` elige otro
  binario. Se han ejecutado también con fish 4.0.2, 4.3.3 y 4.9.3.
- **Pantalla renderizada**: cada byte se pasa también al emulador `vt100`, y
  las aserciones comprueban lo que vería el usuario: que no quedan filas de
  sugerencias tras aceptar, que la salida de un comando ocupa la fila
  siguiente al prompt, que Ctrl-C/Ctrl-G/Enter vacío no dejan la lista, que
  la lista cabe al final de una terminal pequeña y se desplaza con el
  elemento resaltado, que las filas recortadas (también con CJK) nunca
  alcanzan la última columna, que un comando multilínea se acepta y se
  ejecuta, etc. Un binario envoltorio registra las llamadas para comprobar
  los argumentos del protocolo, la caché y las ráfagas de teclas.
- **Comparativa antes/después** (`scripts/showcase.sh`,
  `examples/showcase/`): ejecuta cada escenario con dos binarios (por defecto
  v0.1.6 y este checkout) en shells reales dentro de un PTY con el mismo
  arnés, captura las pantallas de `vt100` con colores y cursor, y escribe un
  informe HTML con ambas pantallas lado a lado. Cada escenario declara la
  mejora que demuestra; `--strict` falla si la pantalla "después" no la
  muestra o la de "antes" ya la mostraba. `scripts/try.sh` complementa las
  pruebas automáticas con pruebas manuales en un entorno aislado.
- **CI**: las pruebas se ejecutan en Ubuntu (zsh y fish 4 del PPA
  `fish-shell/release-4`) y macOS (Bash y fish de Homebrew), con las pruebas
  de Fish obligatorias; después se validan los scripts generados con
  `bash -n`, `zsh -n` y `fish --no-execute`. Además se comprueban la MSRV
  (1.88), `cargo-deny` y la compilación de los cuatro objetivos de release
  (macOS x86_64/arm64; Linux x86_64/aarch64 con musl estático, verificado con
  `file`).

## Windows

Windows no es un objetivo inmediato: PSReadLine ya ofrece una solución nativa
de historial y predicción. El núcleo sigue sin dependencias de Windows para
que una futura integración propia siga siendo posible.

## Decisiones pendientes

- **Publicar una versión.** v0.1.6 no tiene `init fish` ni el protocolo v2, y
  el instalador descarga la última versión publicada: hasta la próxima, el
  instalador con `--shell fish` configura un `init fish` que v0.1.6 no
  reconoce.
- **`init bash` y la configuración.** El script de Bash ya no depende de la
  configuración, pero `init bash` todavía la carga; podría dejar de hacerlo.
- **Cambios de tamaño.** Ningún adaptador reacciona a `SIGWINCH`: la lista se
  adapta al nuevo ancho con la siguiente tecla. Hacerlo antes exigiría
  redibujar desde una señal sin romper el redibujado del propio shell.
- **Fish**: un redibujado completo del prompt (prompts asíncronos,
  `commandline -f repaint`) borra la lista hasta la siguiente tecla, y el
  *bracketed paste* no la actualiza hasta la siguiente tecla. No hay un hook
  de fish que permita volver a dibujarla en ese momento.
- **Bash**: el comando `.` del modo vi no repite el texto insertado por el
  adaptador; Backspace termina una búsqueda incremental con Ctrl-R; los
  cortes consecutivos ya no se acumulan en una sola entrada del *kill ring*.
- **Zsh**: con `PROMPT_SUBST`, la altura del prompt se estima con el texto
  `$(...)` sin expandir.
- **`fuzzy` con historiales muy grandes**: lee todo el historial (unos
  95-125 ms con un millón de líneas). Si llega a ser un problema, se podría
  limitar a las entradas más recientes antes de plantear una caché.
- **Pruebas manuales** en Terminal.app, iTerm2 y otras terminales, más allá
  del emulador `vt100`; `scripts/try.sh` las hace fáciles sin tocar la
  instalación.
