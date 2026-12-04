# rRsReadLine

Sugerencias de historial para Zsh, Bash y Fish, construido en Rust y con un núcleo
independiente del shell.

El proyecto separa el motor de sugerencias de las integraciones específicas de
cada shell. La documentación principal está disponible en
[`README.md`](README.md), en inglés. Los cambios relevantes se recogen en
[`CHANGELOG.md`](CHANGELOG.md) (en inglés).

## Estado

El núcleo y las integraciones de Zsh/ZLE, Bash/Readline y Fish están
funcionales en macOS y Linux y tienen pruebas de pseudo-terminal en CI.
Windows queda deliberadamente pospuesto porque PSReadLine ya ofrece esta
experiencia.

La última versión publicada es v0.1.6. La mayor parte de lo que describe este
README (el adaptador de Fish, las sugerencias multilínea, el recorte según el
ancho, el desplazamiento de la lista, la búsqueda fuzzy y los binarios Linux
estáticos) está en `main` y aparece en "Unreleased" del
[registro de cambios](CHANGELOG.md). Hasta la próxima versión, pruébalo con
[`scripts/try.sh`](#probarlo-sin-instalar) o compílalo desde el código fuente.

## Compatibilidad

| Componente | Estado |
| --- | --- |
| Motor de sugerencias Rust | Portable por diseño |
| Zsh 5.3+ en macOS y Linux | Soportado; probado en CI |
| Bash 4.4+ en macOS (Homebrew) y Linux | Soportado; probado en CI y con Bash 4.4 a 5.3. Bash 4.0 a 4.3 no se han probado |
| Bash 3.2 incluido con macOS | No soportado |
| Fish 4.0+ en macOS y Linux | Soportado; probado en CI (fish 4 de Homebrew y del PPA fish-shell/release-4) y con fish 4.0, 4.3 y 4.9. Fish 3.x no está soportado |
| Binarios precompilados | macOS x86_64 y arm64; Linux x86_64 y aarch64 (musl estático, sin depender de glibc) |
| PowerShell/Windows | Pospuesto; PSReadLine es la alternativa recomendada |

## Probarlo sin instalar

[`scripts/try.sh`](scripts/try.sh) abre tu shell con una compilación de
rrsreadline dentro de un entorno temporal que se borra al salir. Tu archivo de
arranque se carga sin su bloque de rrsreadline (así conservas tu prompt y tus
plugins), el historial es una copia del tuyo (o un historial de demostración),
y nunca se modifican el binario instalado, tus archivos de arranque ni tu
historial real. Compilar el checkout requiere Rust 1.88 o posterior:

```sh
git clone https://github.com/luisgamas/rrsreadline
cd rrsreadline
scripts/try.sh                              # este checkout, en tu shell de login (Zsh por defecto)
scripts/try.sh --history demo               # historial de demostración: comandos largos, con acentos, CJK y multilínea
scripts/try.sh --shell bash --history demo  # Bash 4.4+ (en macOS se usa automáticamente el Bash de Homebrew)
scripts/try.sh --shell fish --history demo  # fish 4.0+
scripts/try.sh --version v0.1.6             # la última versión publicada, para comparar en otra ventana
```

Las versiones publicadas se descargan para tu sistema, se verifican con los
checksums SHA-256 de la release y se guardan en `~/.cache/rrsreadline-try/`
(v0.1.6 no tiene adaptador de Fish). Si te convence la compilación,
`scripts/try.sh --install` la copia sobre `~/.local/bin/rrsreadline` tras hacer
una copia de seguridad del binario actual, y `scripts/try.sh --restore`
recupera la copia más reciente; ambos piden confirmación y nunca editan
archivos de arranque. Consulta `scripts/try.sh --help` para `--command`,
`--keep` y las variables de entorno.

Para ver los cambios desde v0.1.6 sin escribir nada, `scripts/showcase.sh
--open` ejecuta cada escenario en shells reales con los dos binarios y abre un
informe con las pantallas lado a lado (consulta
[Comparativa antes y después](#comparativa-antes-y-después)).

## Objetivos

- Sugerir comandos del historial mientras se escribe.
- Navegar por las sugerencias con las teclas de dirección.
- Aceptar o cancelar una sugerencia sin perder el buffer actual.
- Mantener el núcleo independiente del shell y del sistema operativo.
- Proporcionar adaptadores separados para Zsh, Bash y Fish.

## Alcance en Windows

rRsReadLine se enfoca en macOS y Linux. Windows ya cuenta con una solución
madura de historial y predicción mediante PSReadLine, por lo que el adaptador
nativo de rRsReadLine para Windows queda deliberadamente pospuesto. El núcleo
sigue siendo portable por si más adelante resulta útil crear esa integración.

## Instalación

### Binario precompilado

El instalador detecta tu shell padre, descarga el archivo de release para
macOS o Linux (binarios musl estáticos en Linux), verifica su checksum
SHA-256, instala el binario en `~/.local/bin` y configura el archivo de inicio
del shell sin requerir Rust:

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh
```

Después abre una nueva terminal. El instalador añade un bloque idempotente y
marcado (`# >>> rrsreadline initialize >>>`) a `~/.zshrc` para Zsh,
`~/.bashrc` para Bash en Linux o `~/.bash_profile` para Bash en macOS. Para
Fish escribe el mismo bloque en `~/.config/fish/conf.d/rrsreadline.fish` (bajo
`$XDG_CONFIG_HOME` si está definido). Antes de la primera modificación crea
una copia de respaldo en `<archivo-de-inicio>.rrsreadline.bak` y nunca añade
un segundo bloque de integración (en Fish, tampoco si `config.fish` ya carga
rrsreadline). Si el `bash` del `PATH` es anterior a Bash 4.4, `fish` es
anterior a 4.0, o la versión descargada no admite ese shell (`rrsreadline init
<shell>` falla, por ejemplo Fish con v0.1.6), instala el binario pero no
modifica el archivo de inicio.

Opciones del instalador:

- `--shell zsh`, `--shell bash` o `--shell fish` si la detección automática
  (`--shell auto`, la predeterminada) no está disponible; `--shell none` o
  `--no-config` para instalar solo el binario. `--shell fish` necesita una
  versión con el adaptador de Fish, que v0.1.6 no tiene (consulta
  [Fish](#fish)); con v0.1.6 el instalador omite la configuración de Fish en
  lugar de escribir una que falle.
- `RRSREADLINE_VERSION=vX.Y.Z` instala una versión específica (las versiones
  hasta v0.1.6 solo tienen archivos Linux con glibc, que el instalador elige
  automáticamente).
- `RRSREADLINE_INSTALL_DIR=/ruta/personalizada` elige otro destino.

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh -s -- --shell zsh
```

### Seguridad de la instalación

El instalador usa HTTPS, verifica el archivo de release descargado contra los
checksums SHA-256 publicados antes de instalarlo, solo escribe en el directorio
del binario y el archivo de inicio seleccionados, crea un respaldo antes de la
primera modificación y no requiere `sudo`. El comando predeterminado ejecuta el
script desde la rama `main`; en entornos auditados conviene revisar o fijar el
script y la versión del release en lugar de usar un comando `curl | sh` sin
fijar.

### Compilar desde el código fuente

Los desarrolladores con Rust (1.88 o posterior) pueden instalar directamente
la versión más reciente del código fuente:

```sh
cargo install --git https://github.com/luisgamas/rrsreadline --locked
```

O compilar una copia local y probarla en la sesión actual:

```sh
cargo build --release
eval "$(./target/release/rrsreadline init zsh)"   # o: init bash
./target/release/rrsreadline init fish | source  # en fish
```

### Configuración manual

Sin el instalador, añade una línea cerca del final del archivo de inicio,
después de frameworks y plugins:

```sh
eval "$(rrsreadline init zsh)"    # ~/.zshrc
eval "$(rrsreadline init bash)"   # ~/.bashrc (~/.bash_profile para shells de login en macOS)
```

En Fish, añade esto a `~/.config/fish/config.fish` o a un archivo de
`~/.config/fish/conf.d/`:

```fish
rrsreadline init fish | source
```

Usa la ruta absoluta del binario si no está en el `PATH`. El script generado
llama al binario por la ruta absoluta desde la que se generó.

Para desinstalar, elimina el bloque marcado (o la línea `eval`) del archivo de
inicio y borra `~/.local/bin/rrsreadline`.

## Cómo se comporta la lista de sugerencias

Los tres shells comparten el mismo modelo:

- **Al escribir** aparece bajo el prompt una lista con entradas del historial
  que coinciden con el texto anterior al cursor (consulta `matching` en
  [Configuración](#configuración)): de la más reciente a la más antigua, o de
  mejor a peor coincidencia con la búsqueda fuzzy, y sin duplicados. Nunca se
  sugiere una entrada igual al texto escrito.
- **Cada fila ocupa una línea de la terminal.** Los comandos largos se cortan
  al ancho de la terminal con `…` (los caracteres anchos de CJK cuentan como
  dos columnas), los comandos multilínea (`for … do … done`) se muestran con
  ` ↵ ` entre sus líneas, los tabuladores como un espacio y los demás
  caracteres de control como `?`. Si el locale no es UTF-8 se usan `...` y
  ` \n `.
- **La lista cabe en la pantalla.** Solo usa las filas que quedan debajo del
  prompt y de la línea que se edita, y se desplaza para que el elemento
  resaltado siga visible. Tras cambiar el tamaño de la terminal, la lista se
  vuelve a pedir para el nuevo ancho con la siguiente tecla.
- **Up/Down** resaltan un elemento (`❯`, o `>` si el locale no es UTF-8). La
  lista es circular.
- **Enter o Tab** sobre un elemento resaltado lo aceptan en la línea **sin
  ejecutarlo**: la línea contiene el comando completo (un comando multilínea
  queda como una línea de varias líneas), el cursor queda al final y la lista
  desaparece. Pulsa Enter otra vez para ejecutarlo.
- **Editar la línea** (escribir, Backspace, Delete, ...) vuelve a mostrar la
  lista para el nuevo texto.
- **Ejecutar** una línea (Enter sin elemento resaltado), **Ctrl-C**,
  **Ctrl-G** y **Enter en una línea vacía** borran primero la lista, así que la
  salida de los comandos nunca se mezcla con las sugerencias y el siguiente
  prompt empieza sin lista.
- **Escape** oculta la lista. Mientras está oculta, o si no hay sugerencias,
  Up/Down ejecutan el comando de historial nativo que las teclas tenían
  asignado antes (por ejemplo `up-line-or-beginning-search` en Zsh,
  `history-search-backward` desde `~/.inputrc` en Bash o `up-or-search` en
  Fish).
- **Tab** sin elemento resaltado conserva el completado nativo del shell.
- **F2** alterna la lista sin cambiar la línea (solo Zsh).

Las sugerencias se leen del archivo de historial del shell (`$HISTFILE` en Zsh
y Bash, el archivo de la sesión en Fish); rrsreadline nunca lo modifica. Los
comandos multilínea se sugieren siempre que el archivo los guarde como una
sola entrada: siempre en Zsh y Fish, y en Bash cuando el historial se escribe
con marcas de tiempo y `lithist` (consulta [Bash](#bash)).

Diferencias entre shells:

| | Zsh | Bash | Fish |
| --- | --- | --- | --- |
| Resaltar un elemento | La línea no cambia hasta aceptar el elemento | El elemento se muestra como vista previa en la línea; escribir o Backspace continúan desde el texto que habías escrito | La línea no cambia hasta aceptar el elemento |
| F2 | Alterna la lista (solo si está libre) | No se asigna | No se asigna |
| Ctrl-P/Ctrl-N | Nativos | Igual que Up/Down donde ejecutan `previous-history`/`next-history` | Nativos |
| Escape | Se asigna en el keymap `emacs` si está libre | Se asigna en `emacs` y `vi-insert`; en `vi-insert` después cambia al modo de comandos | Escape y otras teclas de `cancel` (Ctrl-G) ocultan la lista y después ejecutan su propio comando |
| Modo vi | `viins` está soportado; la lista se oculta en `vicmd` | `vi-insert` está soportado (`set -o vi` antes o después de `init`); `vi-command` no se modifica | Modo de inserción de `fish_vi_key_bindings` y `fish_hybrid_key_bindings`; la lista se oculta en el modo normal |
| Altura del prompt | Estimada a partir de `PS1` con sus secuencias `%` expandidas | Calculada con `${PS1@P}` una vez por prompt | Medida ejecutando `fish_prompt` una vez por prompt |
| Archivo de historial | `$HISTFILE` | `$HISTFILE`; las entradas multilínea requieren `HISTTIMEFORMAT` y `lithist` | `$XDG_DATA_HOME/fish/<sesión>_history` |
| Sugerencias propias del shell | No se modifican | No hay | Las autosugerencias de fish se desactivan |

## Zsh

La integración requiere Zsh 5.3 o posterior (las versiones anteriores muestran
un error y no se asigna nada). Evalúala cerca del final de `~/.zshrc`, después
de frameworks y plugins (oh-my-zsh, zsh-autosuggestions, temas de prompt):

- Sus hooks `zle-line-init`, `zle-line-pre-redraw` y `zle-line-finish` se
  registran con `add-zle-hook-widget`, así que los hooks de otros plugins
  siguen ejecutándose.
- No redefine ningún widget estándar. Con la lista oculta, Up/Down, Enter y Tab
  ejecutan el widget que la tecla tenía asignado antes.
- Las teclas se asignan en los keymaps `emacs` y `viins`, para las flechas en
  modo normal y en modo de cursor de aplicación (`^[[A`/`^[OA`, y
  `kcuu1`/`kcud1` de terminfo). Shift-Tab se asigna a `reverse-menu-complete`
  solo si está libre.
- Las sugerencias se piden una vez por consulta, ancho de la terminal y
  prompt: moverse por la lista no vuelve a ejecutar `rrsreadline`. Si se
  cambia el tamaño de la terminal, la lista se vuelve a pedir para el nuevo
  ancho con la siguiente tecla.
- Cada fila muestra una representación del comando en una sola línea que
  nunca se parte: los comandos largos se cortan al ancho de la terminal con
  `…` (los caracteres anchos de CJK cuentan como dos columnas) y los comandos
  multilínea (`for … do … done`) se muestran con ` ↵ ` entre sus líneas
  (`...` y ` \n ` si el locale no es UTF-8). Aceptar un elemento siempre
  inserta el comando completo; un comando multilínea queda como una línea de
  varias líneas que Enter ejecuta como siempre.
- La lista solo usa las filas que quedan debajo del prompt y de la línea que
  se edita, y se desplaza para que el elemento resaltado siga visible. La
  altura del prompt se estima a partir de `PS1` con sus secuencias `%`
  expandidas; con `PROMPT_SUBST`, el texto `$(...)` sin expandir cuenta como
  si se imprimiera, así que en terminales muy pequeñas la lista puede ser más
  corta de lo posible.
- Ctrl-C no ejecuta `zle-line-finish`, así que una función `TRAPINT` borra la
  lista. Una función `TRAPINT` existente se sigue ejecutando; una definida
  después de la integración la reemplaza, y un `trap '...' INT` en forma de
  texto no se modifica.

Como Escape también inicia las secuencias de Alt/Meta, Zsh espera `KEYTIMEOUT`
(0,4 s por defecto) tras un Escape aislado antes de ocultar la lista;
rrsreadline no cambia `KEYTIMEOUT`. Define `RRSREADLINE_BIND_ESCAPE=0` antes de
la línea `eval` para no asignar Escape y usa F2 en su lugar. En el modo de
inserción de vi, Escape sigue cambiando al modo de comandos, donde la lista se
oculta.

## Bash

El adaptador de Bash requiere Bash 4.4 o posterior porque utiliza `bind -x`
con las variables modificables `READLINE_LINE` y `READLINE_POINT` y expande el
prompt con `${PS1@P}`. Se prueba con Bash 4.4, 5.0, 5.1, 5.2 y 5.3; las
versiones 4.0 a 4.3 no se han probado. El Bash 3.2 incluido con macOS es
demasiado antiguo: el script generado muestra un aviso y no modifica nada, y
el instalador no toca el archivo de inicio de Bash. Instala una versión actual con Homebrew y úsala como shell:

```sh
brew install bash
```

Detalles y efectos secundarios:

- La lista tiene una fila por sugerencia (hasta `max_suggestions`, que se lee
  en cada búsqueda, así que los cambios de configuración se aplican sin volver
  a evaluar la integración). Solo usa las filas que quedan bajo la línea y se
  desplaza para mantener visible el elemento resaltado. Si el prompt está
  cerca del final de la terminal, la terminal se desplaza para que la lista
  sea visible. El ancho del prompt se calcula una vez por prompt con
  `${PS1@P}`, lo que ejecuta una vez más las sustituciones de comandos de
  `PS1`.
- Cada fila muestra una representación del comando en una sola línea que
  nunca se parte: los comandos largos se recortan al ancho de la terminal con
  `…` (los caracteres anchos CJK cuentan como dos columnas), y los comandos
  multilínea se muestran con ` ↵ ` entre sus líneas (`...` y ` \n ` si el
  locale no es UTF-8). Up/Down muestran como vista previa y Enter/Tab aceptan
  el comando completo; Readline muestra un comando multilínea en varias filas
  y Enter lo ejecuta como siempre. El ancho sigue a `COLUMNS`, así que tras
  cambiar el tamaño de la terminal la lista se vuelve a pedir para el nuevo
  ancho.
- Las teclas que llegan juntas (escritura rápida o un pegado sin *bracketed
  paste*) ejecutan `rrsreadline` una sola vez. Un pegado con *bracketed paste*
  lo inserta el propio Readline; la lista reaparece con la siguiente tecla.
- `PROMPT_COMMAND` (una cadena o, en Bash 5.1+, un array) se amplía sin
  reemplazarlo y se conserva `$?` para los comandos que ya contenía. No se
  instala ninguna trampa `DEBUG` ni se cambian variables de Readline como
  `bind-tty-special-chars` o `keyseq-timeout`.
- Bash espera `keyseq-timeout` (0,5 s por defecto) tras un Escape aislado antes
  de ocultar la lista, porque Escape también inicia otras secuencias de
  teclas. Añade `bind 'set keyseq-timeout 50'` a `~/.bashrc` para un Escape más
  rápido (las teclas Meta escritas como Escape seguido de otra tecla tendrán
  que escribirse rápido).
- Se reasignan en los keymaps `emacs` y `vi-insert` las teclas imprimibles,
  Backspace, Enter, Tab (mientras hay un elemento resaltado), Up/Down, Escape
  y Ctrl-G, y Ctrl-P/Ctrl-N donde ejecutan `previous-history`/`next-history`
  (en `vi-insert` conservan `menu-complete`). Como Backspace ya no es `backward-delete-char`, termina una búsqueda
  incremental con Ctrl-R en lugar de editar el texto buscado. Ctrl-W, Ctrl-U,
  Ctrl-K, Alt-D, Alt-Backspace y Delete siguen ejecutando sus comandos de
  Readline y actualizan la lista, pero los cortes consecutivos ya no se
  acumulan en una sola entrada del *kill ring*.
- La entrada no ASCII actualiza la lista en locales UTF-8 cuando la variable
  `convert-meta` de Readline está desactivada.
- Bash guarda un comando multilínea en el archivo de historial como varias
  líneas. rrsreadline solo las mantiene juntas si el archivo empieza con una
  línea de marca de tiempo (`HISTTIMEFORMAT` está definido) y `lithist` está
  activado: cada entrada es entonces todas las líneas hasta la siguiente
  marca, como las vuelve a leer el propio Bash. Sin `lithist`, Bash guarda el
  comando en una línea unida con `;` y se sugiere así; sin marcas de tiempo,
  cada línea es una entrada distinta. Como Bash, rrsreadline lo decide por la
  primera línea del archivo, así que un historial que empieza sin marca de
  tiempo sigue con una entrada por línea. Para tener sugerencias multilínea,
  añade esto antes de la línea `eval`:

  ```bash
  HISTTIMEFORMAT='%F %T '
  shopt -s cmdhist lithist
  ```
- El modo vi (`set -o vi`, antes o después de la línea `eval`) está
  soportado: la lista funciona en modo de inserción, y Escape la oculta y
  luego cambia al modo de comandos como siempre. El keymap `vi-command` no se
  modifica, así que allí `k`/`j` y Up/Down usan el historial nativo. El texto
  escrito en modo de inserción lo inserta el adaptador, así que `.` no lo
  repite.

## Fish

El adaptador de Fish requiere fish 4.0 o posterior (fish 3.x muestra un
mensaje y no se modifica nada). Fish no tiene un equivalente a `POSTDISPLAY` de
Zsh ni un hook que se ejecute tras cada edición, así que el adaptador envuelve
las asignaciones de teclas y dibuja la lista él mismo:

- En el primer prompt (cuando fish ya cargó sus asignaciones, incluida
  `fish_user_key_bindings`) se envuelven todas las asignaciones del modo de
  edición: el modo `default`, o `insert` con `fish_vi_key_bindings` o
  `fish_hybrid_key_bindings`. El envoltorio es una asignación de usuario que
  borra la lista, ejecuta los comandos originales de la tecla y dibuja la
  lista para la línea nueva. Las asignaciones predeterminadas (*presets*) de
  fish nunca se modifican; `bind --user` muestra los envoltorios. Cuando las
  asignaciones cambian (otro estilo de teclas o una asignación añadida
  después), se vuelven a envolver en el siguiente prompt, restaurando antes
  las asignaciones de usuario anteriores.
- Up/Down, Enter, Tab y Escape (y otras teclas asignadas a `cancel`, como
  Ctrl-G) actúan sobre la lista cuando está visible; si no, ejecutan los
  comandos que tenían antes, por ejemplo `up-or-search` o un
  `history-prefix-search-backward` propio. Tab sin elemento resaltado abre el
  paginador de completado de fish, que sustituye a la lista hasta cerrarse.
- La lista se dibuja con secuencias de escape debajo de la línea, limitada a
  las filas que quedan bajo el prompt (que se mide ejecutando `fish_prompt`
  una vez por prompt) y se desplaza con el elemento resaltado. Las filas usan
  la misma representación de una línea que en los otros shells (`…`, ` ↵ `);
  al aceptar se inserta el comando completo, y un comando multilínea queda
  como una línea de varias filas.
- Ejecutar una línea, Ctrl-C y un Enter vacío borran antes la lista. Un
  manejador de `fish_preexec` y otro de `fish_prompt` borran lo que quede si
  la línea termina de otra forma.
- El historial es el archivo de la sesión actual:
  `$XDG_DATA_HOME/fish/<sesión>_history` (por defecto
  `~/.local/share/fish/fish_history`), donde la sesión es `$fish_history`
  (`fish` por defecto). Fish lo escribe tras cada comando, así que los
  comandos nuevos se sugieren enseguida.
- Las autosugerencias propias de fish (el texto gris tras el cursor) se
  desactivan (`set -g fish_autosuggestion_enabled 0`): se calculan en segundo
  plano y una larga pasaría a la fila donde se dibuja la lista, que ya muestra
  el mismo historial. Vuelve a poner la variable a `1` después de la línea
  `rrsreadline init fish | source` para conservar ambas.
- Un redibujado completo del prompt (por ejemplo, de un prompt asíncrono o de
  `commandline -f repaint`) borra la lista hasta la siguiente tecla. Un pegado
  con *bracketed paste* lo inserta el propio fish; la lista se actualiza con
  la siguiente tecla.
- En fish 4.0.0 a 4.0.8, un error de fish hace que la asignación genérica
  entre en un bucle si ejecuta un comando del shell, así que ahí se envuelven
  una a una las teclas ASCII imprimibles, y los demás caracteres actualizan la
  lista con la siguiente tecla. Las asignaciones que `bind` muestra con
  secuencias `\u`/`\X` (teclas de uso privado) no se envuelven, porque fish
  4.3 y anteriores las vuelven a leer como la asignación genérica.

El adaptador de Fish aún no está en ninguna versión publicada: v0.1.6 no tiene
`init fish`. Hasta la próxima versión, compílalo desde el código fuente o usa
`scripts/try.sh --shell fish` (y `--install`), y después añade la línea de
[Configuración manual](#configuración-manual).

## Configuración

La configuración es opcional y común a todos los shells. Se lee desde
`$XDG_CONFIG_HOME/rrsreadline/config.toml` si ese archivo existe o, en caso
contrario, desde `~/.config/rrsreadline/config.toml`. Todas las claves son
opcionales:

```toml
matching = "prefix"        # "prefix", "contains" o "fuzzy"
max_suggestions = 10
case_sensitive = false
# history_file = "~/.zsh_history"
```

- `matching`:
  - `prefix` (predeterminado) sugiere las entradas que empiezan por el texto
    escrito.
  - `contains` sugiere las entradas que lo contienen en cualquier posición.
  - `fuzzy` sugiere las entradas que contienen los caracteres escritos en
    orden (espacios incluidos), de mejor a peor: puntúan más las
    coincidencias al inicio del comando o de una palabra y los caracteres
    consecutivos, y entre coincidencias parecidas gana la más reciente. Por
    ejemplo, `gco` encuentra `git checkout main`.
- `max_suggestions` es la longitud de la lista; además se recorta a las filas
  disponibles bajo el prompt.
- `case_sensitive` se aplica a todos los modos de `matching`.

Un valor inválido vuelve a su valor predeterminado en lugar de descartar todo
el archivo, y las claves desconocidas se ignoran; `rrsreadline doctor` informa
de ambos casos. Los cambios se aplican en la siguiente búsqueda de
sugerencias, sin volver a evaluar la integración.

El archivo de historial se elige en este orden:

1. `history_file` del archivo de configuración, si está definido (se expande
   `~`).
2. El archivo que la integración pasa con `--history-file`: `$HISTFILE` en Zsh
   y Bash; en Fish, el archivo de la sesión actual,
   `$XDG_DATA_HOME/fish/<sesión>_history` (`~/.local/share/fish/` si
   `XDG_DATA_HOME` no está definido), donde la sesión es `$fish_history`
   (`fish` por defecto).
3. `~/.zsh_history`, `~/.bash_history` o, para Fish,
   `$XDG_DATA_HOME/fish/fish_history` (`~/.local/share/fish/fish_history`).

Deja `history_file` sin definir salvo que necesites ignorar el archivo propio
del shell.

## Solución de problemas

Ejecuta `rrsreadline doctor` para revisar el archivo de configuración
(incluidas las advertencias sobre claves desconocidas o valores inválidos), la
configuración efectiva, el historial en uso con su número de entradas y el
locale. Termina con código 1 si encuentra errores. Pásale el mismo historial
que usa la integración:

```sh
rrsreadline doctor --shell zsh --history-file "$HISTFILE"
rrsreadline doctor --shell bash --history-file "$HISTFILE"
rrsreadline doctor --shell fish   # en fish; añade --history-file para una sesión de $fish_history
```

Problemas frecuentes:

- **No aparecen comandos recientes.** La lista lee el archivo de historial, y
  los shells suelen escribirlo al salir. Usa `setopt INC_APPEND_HISTORY` (o
  `SHARE_HISTORY`) en Zsh, o añade `history -a` a `PROMPT_COMMAND` antes de la
  línea `eval` en Bash, para que los comandos estén disponibles al momento.
  Fish escribe su historial tras cada comando.
- **Faltan los comandos multilínea en Bash.** Consulta `HISTTIMEFORMAT` y
  `lithist` en [Bash](#bash). El archivo de historial debe empezar con una
  línea de marca de tiempo; un archivo anterior sin marcas sigue con una
  entrada por línea.
- **No pasa nada en Bash en macOS.** Revisa `bash --version`; el Bash 3.2 del
  sistema no está soportado.
- **Aparece `>` en lugar de `❯`.** El locale no es UTF-8; `doctor` muestra el
  `LC_ALL`/`LC_CTYPE`/`LANG` efectivo.
- **Up/Down perdieron un widget de historial personalizado.** rrsreadline
  recurre a la asignación que existía al evaluar la integración, así que
  evalúala después de plugins y asignaciones de teclas (Fish vuelve a envolver
  sus asignaciones en el siguiente prompt cuando cambian).
- **Escape tarda en responder.** Consulta `KEYTIMEOUT` (Zsh) y
  `keyseq-timeout` (Bash) más arriba.

## Desarrollo

La versión mínima de Rust soportada (MSRV) es 1.88.

```sh
cargo test --all-targets --locked -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo deny check   # requiere cargo-deny
```

En sistemas Unix, `cargo test` también ejecuta pruebas de integración de Bash,
Zsh y Fish en un pseudo-terminal y comprueba la pantalla renderizada con el emulador
de terminal `vt100`. Se ejecutan con un `HOME` temporal y un locale UTF-8,
independientes de tu propia configuración de shell. Las pruebas de Zsh
requieren `zsh` en el `PATH`; las de Bash se omiten si el `bash` del `PATH` es
anterior a 4.4, así que en macOS pon un Bash de Homebrew primero en el `PATH`.
Las de Fish se omiten si no hay fish 4.0 o posterior en el `PATH` (`brew install
fish`, o el PPA `ppa:fish-shell/release-4` en Ubuntu); `RRSREADLINE_TEST_FISH`
elige otro binario de fish y `RRSREADLINE_REQUIRE_FISH=1` hace que fallen en
lugar de omitirse, como en CI. El arnés compartido está en
`tests/common/mod.rs`; responde a las consultas que fish envía a la terminal al
arrancar.

### Comparativa antes y después

Consulta [Probarlo sin instalar](#probarlo-sin-instalar) para
`scripts/try.sh`. Para comprobaciones automatizadas, `scripts/try.sh --command
'rrsreadline doctor'` ejecuta un comando en la shell aislada en lugar de una
sesión interactiva y falla si tu archivo de historial real cambió.

`scripts/showcase.sh` compara v0.1.6 (o `--before RUTA`) con este checkout (o
`--after RUTA`): cada escenario de `examples/showcase/scenarios.rs` se ejecuta
con los dos binarios en una shell real dentro de un pseudo-terminal, y las
pantallas se escriben lado a lado en `target/showcase/index.html`
(autocontenido, en español), con un resumen en `report.md`. Cada escenario
comprueba que la pantalla "después" muestra la mejora y la de "antes" no. Usa
`--open` para abrir el informe, `--only ID` para ejecutar solo algunos
escenarios y `--list` para listarlos. Los escenarios de Bash necesitan Bash
4.4+ (en macOS se usa automáticamente el Bash de Homebrew). Para añadir un
escenario, sigue el comentario al principio de `scenarios.rs`.

GitHub Actions ejecuta estas comprobaciones en Ubuntu y macOS (con Bash de
Homebrew y fish 4, de Homebrew o del PPA `fish-shell/release-4`), valida los
scripts generados de Zsh, Bash y Fish con `zsh -n`, `bash -n` y
`fish --no-execute`, y añade una verificación de la MSRV, `cargo-deny` (avisos de
seguridad, licencias, prohibiciones y orígenes) y una compilación de cada
objetivo de release. Publicar una etiqueta `v*` ejecuta las pruebas, compila
los archivos de release y los publica con un archivo de checksums. Dependabot
mantiene actualizadas las dependencias de Cargo y de GitHub Actions.

La arquitectura y el roadmap están documentados en
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) y
[`docs/ROADMAP.md`](docs/ROADMAP.md). Consulta [`CHANGELOG.md`](CHANGELOG.md)
para las notas de cada versión.

## Licencia

MIT. Consulta [`LICENSE`](LICENSE).
