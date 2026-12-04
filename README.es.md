# rRsReadLine

Sugerencias de historial para shells, construido en Rust y con un núcleo
independiente del shell.

El proyecto separa el motor de sugerencias de las integraciones específicas de
cada shell. La documentación principal está disponible en
[`README.md`](README.md), en inglés.

## Estado

El núcleo y las integraciones de Zsh/ZLE y Bash/Readline están funcionales.
Las integraciones Unix se validan en macOS y Linux mediante pruebas locales y
de CI. Windows queda deliberadamente pospuesto porque PSReadLine ya ofrece
esta experiencia.

## Compatibilidad

| Componente | Estado |
| --- | --- |
| Motor de sugerencias Rust | Portable por diseño |
| macOS + Zsh | Validado |
| Linux + Zsh | Validado en CI |
| Bash 4+ | Validado en macOS y Linux |
| Fish | Planeado |
| PowerShell/Windows | PSReadLine es la alternativa recomendada |

## Objetivos

- Sugerir comandos del historial mientras se escribe.
- Navegar por las sugerencias con las teclas de dirección.
- Aceptar o cancelar una sugerencia sin perder el buffer actual.
- Mantener el núcleo independiente del shell y del sistema operativo.
- Proporcionar adaptadores separados para Zsh, Bash, Fish y PowerShell.

## Alcance en Windows

rRsReadLine se enfocará en macOS y Linux. Windows ya cuenta con una solución
madura de historial y predicción mediante PSReadLine, por lo que el adaptador
nativo de rRsReadLine para Windows queda deliberadamente pospuesto. El núcleo
seguirá siendo portable por si más adelante resulta útil crear esa integración.

## Instalación

### Binario precompilado

El instalador detecta tu shell padre, descarga el binario de release para
macOS o Linux, verifica su checksum SHA-256, lo instala en `~/.local/bin` y
configura el archivo de inicio del shell sin requerir Rust:

```sh
curl --fail --silent --show-error --location \
  https://raw.githubusercontent.com/luisgamas/rrsreadline/main/scripts/install.sh \
  | sh
```

Después abre una nueva terminal. El instalador añade un bloque idempotente y
marcado a `~/.zshrc` para Zsh, `~/.bashrc` para Bash en Linux o
`~/.bash_profile` para Bash en macOS. Antes de modificarlo crea una copia de
respaldo en `<archivo-de-inicio>.rrsreadline.bak` y nunca añade un segundo
bloque de integración.

Usa `--shell zsh` o `--shell bash` si la detección automática no está
disponible. Usa `--no-config` para instalar únicamente el binario. Define
`RRSREADLINE_VERSION=vX.Y.Z` para instalar una versión específica o
`RRSREADLINE_INSTALL_DIR=/ruta/personalizada` para elegir otro destino:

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

Los desarrolladores con Rust pueden instalar directamente la versión más
reciente del código fuente:

```sh
cargo install --git https://github.com/luisgamas/rrsreadline --locked
```

## Probarlo con Zsh

Compila el binario y evalúa la integración en la sesión actual de Zsh:

```sh
cargo build --release
eval "$(./target/release/rrsreadline init zsh)"
```

Para activarlo permanentemente, añade lo siguiente a `~/.zshrc`, usando la
ruta absoluta al binario:

```sh
eval "$(/ruta/absoluta/a/rrsreadline/target/release/rrsreadline init zsh)"
```

Mientras escribes, una lista bajo el prompt muestra sugerencias del historial
para el texto anterior al cursor:

- Up/Down resaltan un elemento (`❯`, o `>` si el locale no es UTF-8). El
  buffer no cambia hasta que aceptas el elemento con Enter o Tab.
- Al aceptar, el buffer contiene el elemento, el cursor queda al final y la
  lista desaparece. Sigue oculta hasta que editas la línea; cualquier edición
  (escribir, Backspace, Delete, ...) muestra sugerencias para el nuevo texto.
- Enter sin ningún elemento resaltado ejecuta el comando. Primero se borra la
  lista, así que la salida empieza en la fila siguiente al prompt y el
  siguiente prompt empieza sin lista. Ctrl-C y Ctrl-G también la borran.
- Escape oculta la lista y devuelve Up/Down al historial nativo; F2 alterna la
  lista sin cambiar el buffer. Tab conserva el completado nativo de comandos,
  rutas y archivos de Zsh cuando no hay ningún elemento resaltado.

La integración requiere Zsh 5.3 o posterior. Evalúala cerca del final de
`~/.zshrc`, después de frameworks y plugins (oh-my-zsh, zsh-autosuggestions,
temas de prompt):

- Sus hooks `zle-line-init`, `zle-line-pre-redraw` y `zle-line-finish` se
  registran con `add-zle-hook-widget`, así que los hooks de otros plugins
  siguen ejecutándose.
- No redefine ningún widget estándar. Con la lista oculta, Up/Down, Enter y Tab
  ejecutan el widget que la tecla tenía asignado antes (por ejemplo
  `up-line-or-beginning-search` de oh-my-zsh).
- Las teclas se asignan en los keymaps `emacs` y `viins`, para las flechas en
  modo normal y en modo de cursor de aplicación (`^[[A`/`^[OA`, y
  `kcuu1`/`kcud1` de terminfo).
- Las sugerencias se leen de `$HISTFILE` y se piden una vez por consulta:
  moverse por la lista no vuelve a ejecutar `rrsreadline`.
- Ctrl-C no ejecuta `zle-line-finish`, así que una función `TRAPINT` borra la
  lista. Una función `TRAPINT` existente se sigue ejecutando; una definida
  después de la integración la reemplaza, y un `trap '...' INT` en forma de
  texto no se modifica.

Escape solo se asigna en el keymap `emacs` si está libre. Como Escape también
inicia las secuencias de Alt/Meta, Zsh espera `KEYTIMEOUT` (0,4 s por defecto)
tras un Escape aislado antes de ocultar la lista; rrsreadline no cambia
`KEYTIMEOUT`. Define `RRSREADLINE_BIND_ESCAPE=0` antes de la línea `eval` para
no asignar Escape y usa F2 en su lugar. En el modo de inserción de vi, Escape
sigue cambiando al modo de comandos, donde la lista se oculta.

La configuración opcional se lee desde
`$XDG_CONFIG_HOME/rrsreadline/config.toml` si ese archivo existe, o en caso
contrario desde `~/.config/rrsreadline/config.toml` (para Zsh y Bash). Todas las
claves son opcionales:

```toml
matching = "prefix"        # o "contains"
max_suggestions = 10
case_sensitive = false
# history_file = "~/.zsh_history"
```

El valor predeterminado es de 10 sugerencias. Cambia `max_suggestions` para
modificar el límite. Después de cambiarlo, vuelve a evaluar `rrsreadline init
bash` en Bash. Un valor inválido vuelve a su valor predeterminado en lugar de
descartar todo el archivo.

El archivo de historial se elige en este orden: `history_file` del archivo de
configuración si está definido, después el archivo que la integración del
shell pasa con `--history-file` (el `$HISTFILE` del shell) y por último
`~/.zsh_history` o `~/.bash_history`. Deja `history_file` sin definir salvo que
necesites ignorar `$HISTFILE`. Los comandos multilínea nunca se sugieren.

Ejecuta `rrsreadline doctor` para revisar el archivo de configuración (incluidas
las advertencias sobre claves desconocidas o valores inválidos), la
configuración efectiva, el historial en uso y el locale:

```sh
rrsreadline doctor --shell zsh --history-file "$HISTFILE"
```

## Bash

El adaptador de Bash requiere Bash 4 o posterior porque utiliza las variables
modificables `READLINE_LINE` y `READLINE_POINT`. El Bash 3.2 incluido con
macOS es demasiado antiguo para una integración completa. Instala una versión
actual con Homebrew:

```sh
brew install bash
```

Después inicia ese Bash y evalúa:

```sh
eval "$(rrsreadline init bash)"
```

Usa Up/Down para navegar y Enter para ejecutar el comando seleccionado.
Presiona Escape para ocultar las predicciones y devolver Up/Down al historial
nativo. Tab conserva el completado nativo de comandos,
rutas y archivos de Bash.

## Desarrollo

La versión mínima de Rust soportada (MSRV) es 1.88.

```sh
cargo test --all-targets --locked -- --test-threads=1
cargo fmt --all -- --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo deny check   # requiere cargo-deny
```

En sistemas Unix, `cargo test` ejecuta pruebas de integración PTY para Bash y
Zsh. Las pruebas de Bash requieren Bash 4+ y las de Zsh requieren `zsh` en
`PATH`; se ejecutan con un `HOME` temporal y una configuración regional UTF-8,
independientes de tu propia configuración de shell. El arnés compartido está en
`tests/common/mod.rs`. GitHub Actions ejecuta estas comprobaciones en macOS y
Linux, además de una verificación de la MSRV, `cargo-deny` (avisos de
seguridad, licencias, prohibiciones y orígenes) y una compilación de cada
objetivo de release.

La arquitectura y el roadmap están documentados en
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) y
[`docs/ROADMAP.md`](docs/ROADMAP.md).

## Licencia

MIT. Consulta [`LICENSE`](LICENSE).
