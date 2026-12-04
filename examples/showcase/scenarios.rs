//! The showcase scenarios: every before/after comparison lives here.
//!
//! # Adding a scenario
//!
//! Write a function that returns a `Scenario` and add it to the list in
//! [`all`] (the order of that list is the order of the report). A scenario
//! has:
//!
//! - an `id` (used as the HTML anchor and with `--only`), a Spanish title,
//!   an explanation of what changed and why it matters (`explain`), and the
//!   short "antes"/"después" texts of the summary table (`summary`);
//! - a shell: [`Shell::Zsh`], [`Shell::Bash`] or [`Shell::Fish`] (a real
//!   shell in a pseudo-terminal, prompt `demo% ` / `demo$ ` / `demo> `) or
//!   [`Shell::Cli`] (each step runs the binary, or a `sh -c` line with
//!   `Step::sh`). The report groups the summary table by shell;
//! - a history fixture (`history`, raw bytes written to `~/.zsh_history`,
//!   `~/.bash_history` or Fish's `fish_history` in a temporary `HOME`; or
//!   `generated_history` for large files, which the report only describes),
//!   and optionally a configuration file (`config`), environment variables
//!   (`env`), a window size (`size`, default 12x80) and shell code to run
//!   before or after the integration is loaded (`prelude`, `epilogue`);
//! - `after_only()` when the "before" binary does not have the feature, so
//!   its panels show "No disponible";
//! - steps. Each step sends keys (`Step::keys`) or runs a command
//!   (`Step::run`, `Step::sh`; `timed(n)` shows the median of n runs and
//!   `closed_stdout()` writes to a pipe nobody reads), waits for the screen
//!   (`until`, default: until the terminal is quiet; `pause` for timed keys
//!   such as Escape) and may state the improvement it demonstrates
//!   (`expect`, or `expect_versus` to compare both sides, e.g. timings).
//!   The "after" binary must satisfy every check; the summary marks the
//!   scenario ✅ when it does and the "before" binary fails at least one.
//!
//! Checks receive a [`Screen`] (rendered rows plus helpers such as
//! `prompt_row`, `list`, `has_list`, `without_list`, `has_line`,
//! `median_ms`, `exit_code`). Waiting never fails: when a condition is not
//! reached the screen is captured as it is, so scenarios must not rely on
//! the "before" binary responding. Fish scenarios are skipped when fish 4.0+
//! is not installed.
//!
//! Run a single scenario while writing it:
//! `cargo run --example showcase -- --before OLD --after NEW --only my-id`
//! and read `target/showcase/screens.txt`.

use crate::model::keys::{APP_DOWN, APP_UP, BACKSPACE, CTRL_C, DOWN, ENTER, ESCAPE, TAB, UP};
use crate::model::{Scenario, Screen, Shell, Step};
use unicode_width::UnicodeWidthStr;

pub fn all() -> Vec<Scenario> {
    vec![
        // Zsh
        zsh_ejecutar(),
        zsh_aceptar(),
        zsh_ctrl_c(),
        zsh_sin_repetir(),
        zsh_oh_my_zsh(),
        zsh_lang_c(),
        zsh_utf8_invalido(),
        zsh_no_ascii(),
        zsh_largas(),
        zsh_cjk(),
        zsh_multilinea(),
        zsh_ventana_baja(),
        zsh_fuzzy(),
        // Bash
        bash_enter_acepta(),
        bash_salida_limpia(),
        bash_abajo(),
        bash_no_ascii(),
        bash_largas(),
        bash_cjk(),
        bash_max_sugerencias(),
        bash_desplazamiento(),
        bash_multilinea(),
        bash_vi(),
        bash_fuzzy(),
        // Fish
        fish_lista(),
        fish_multilinea(),
        fish_largas(),
        // Core and CLI
        cli_rendimiento(),
        cli_pipe_cerrado(),
        cli_protocolo_v2(),
        cli_doctor(),
        cli_utf8_invalido(),
    ]
}

fn zsh_ejecutar() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-ejecutar",
        "Zsh: al ejecutar, la lista desaparece y la salida queda limpia",
    )
    .explain(
        "Antes, al pulsar Enter la lista de sugerencias se quedaba impresa en la terminal \
         y la salida del comando aparecía debajo de ella. Ahora la lista se borra antes de \
         ejecutar, así que la salida queda justo debajo del comando y el siguiente prompt \
         empieza limpio.",
    )
    .summary(
        "La lista queda impresa entre el comando y su salida",
        "La salida aparece justo debajo del comando",
    )
    .history("echo compilado --debug\necho compilado --release\n")
    .step(
        Step::keys(
            "Escribe `echo compilado`: aparece la lista",
            "echo compilado",
        )
        .until("la lista de sugerencias", |s| {
            s.shows_list("echo compilado")
        }),
    )
    .step(
        Step::keys("Enter ejecuta lo escrito", ENTER)
            .until("la salida del comando", |s| s.has_line("compilado"))
            .expect(
                "la salida va justo debajo del comando y no queda ninguna sugerencia",
                |s| {
                    output_right_below(s, "echo compilado", "compilado")
                        && !s.contains("--debug")
                        && !s.contains("--release")
                },
            ),
    )
}

fn zsh_aceptar() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-aceptar",
        "Zsh: aceptar oculta la lista y editar la recupera",
    )
    .explain(
        "Enter (o Tab) sobre una sugerencia resaltada la copia a la línea sin ejecutarla. \
         Antes la lista volvía a aparecer enseguida con sugerencias para el texto aceptado, \
         tapando la terminal; ahora queda oculta hasta que editas la línea, y al editar \
         vuelve con el texto nuevo.",
    )
    .summary(
        "La lista reaparece tras aceptar",
        "La lista se oculta hasta que editas la línea",
    )
    .history("git status\ngit log --oneline\ngit log\n")
    .step(Step::keys("Escribe `git`", "git").until("la lista", |s| s.shows_list("git")))
    .step(
        Step::keys("↓ resalta la sugerencia más reciente", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯ git log")),
    )
    .step(
        Step::keys("Enter acepta la sugerencia (no la ejecuta)", ENTER)
            .until("la línea con `git log`", |s| {
                s.prompt_row("git log").is_some()
            })
            .expect("la línea contiene `git log` y no hay lista", |s| {
                s.without_list("git log")
            }),
    )
    .step(
        Step::keys("Retroceso edita la línea: la lista vuelve", BACKSPACE)
            .until("la línea editada", |s| s.prompt_row("git lo").is_some())
            .expect("la lista vuelve con sugerencias para `git lo`", |s| {
                s.has_list("git lo", &["git log", "git log --oneline"])
            }),
    )
}

fn zsh_ctrl_c() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-ctrl-c",
        "Zsh: Ctrl-C no deja la lista en pantalla",
    )
    .explain(
        "Ctrl-C no ejecuta los ganchos normales de fin de línea de ZLE, así que antes la \
         lista se quedaba impresa debajo de la línea cancelada. Ahora un TRAPINT (que \
         encadena el tuyo si ya tenías uno) la borra.",
    )
    .summary(
        "La lista queda impresa tras cancelar",
        "Solo queda la línea cancelada y un prompt nuevo",
    )
    .history("git status\ngit log\n")
    .step(Step::keys("Escribe `git`", "git").until("la lista", |s| s.shows_list("git")))
    .step(
        Step::keys("Ctrl-C cancela la línea", CTRL_C)
            .until("un prompt nuevo", |s| {
                s.prompt_row("").is_some() && s.prompt_row("git").is_some()
            })
            .expect("no queda ninguna sugerencia en pantalla", |s| {
                !s.has_line("git log") && !s.has_line("git status") && s.ends_with_empty_prompt()
            }),
    )
}

fn zsh_sin_repetir() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-sin-repetir",
        "Zsh: lo que ya escribiste no se sugiere",
    )
    .explain(
        "Cuando el texto escrito coincide exactamente con una entrada del historial, \
         sugerirla no aporta nada y ocupa una fila. Ahora nunca se sugiere el propio texto \
         escrito (en Zsh y en Bash).",
    )
    .summary(
        "Sugiere `git status` al escribir `git status`",
        "Solo sugiere entradas más largas",
    )
    .history("git status --short\ngit status\n")
    .step(
        Step::keys("Escribe `git status` completo", "git status")
            .until("la línea escrita", |s| {
                s.prompt_row("git status").is_some()
            })
            .expect("la lista solo contiene `git status --short`", |s| {
                s.has_list("git status", &["git status --short"])
            }),
    )
}

fn zsh_oh_my_zsh() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-oh-my-zsh",
        "Zsh: ↑/↓ recorren la lista con los atajos de oh-my-zsh",
    )
    .explain(
        "oh-my-zsh activa el modo aplicación del teclado (`echoti smkx`), en el que las \
         flechas envían `ESC O A`/`ESC O B`, y enlaza esas teclas a \
         `up-line-or-beginning-search`. Antes la integración solo enlazaba \
         `ESC [ A`/`ESC [ B`, así que con oh-my-zsh las flechas no movían la selección. \
         Ahora se enlazan las dos variantes (y las de terminfo), y cuando la lista está \
         oculta las flechas siguen ejecutando el widget que tenías.",
    )
    .summary("↑/↓ no recorren la lista", "↑/↓ recorren la lista")
    .prelude(
        "autoload -Uz up-line-or-beginning-search down-line-or-beginning-search\n\
         zle -N up-line-or-beginning-search\n\
         zle -N down-line-or-beginning-search\n\
         bindkey '^[OA' up-line-or-beginning-search\n\
         bindkey '^[OB' down-line-or-beginning-search\n",
    )
    .history("git status\ngit log\n")
    .epilogue("echoti smkx")
    .step(Step::keys("Escribe `git`", "git").until("la lista", |s| s.shows_list("git")))
    .step(
        Step::keys("↓ en modo aplicación", APP_DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯"))
            .expect("se resalta `git log`", |s| {
                s.has_list("git", &["❯ git log", "git status"])
            }),
    )
    .step(
        Step::keys("↑ en modo aplicación", APP_UP)
            .until("la selección se mueve", |s| s.contains("❯ git status"))
            .expect("la selección vuelve a `git status`", |s| {
                s.has_list("git", &["git log", "❯ git status"])
            }),
    )
}

fn zsh_lang_c() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-lang-c",
        "Zsh: marcador ASCII sin locale UTF-8",
    )
    .explain(
        "Con `LANG=C` (o cualquier locale que no sea UTF-8) la terminal no puede mostrar \
         `❯`. Ahora la integración usa `>` como marcador en ese caso (en Zsh y en Bash).",
    )
    .summary(
        "El marcador `❯` se ve corrupto (`<009d>`)",
        "Marcador `>` legible",
    )
    .history("git status\ngit log\n")
    .env("LANG", "C")
    .step(Step::keys("Escribe `git`", "git").until("la lista", |s| s.shows_list("git")))
    .step(
        Step::keys("↓ resalta una sugerencia", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("> git log"))
            .expect("el marcador es `>`", |s| {
                s.has_list("git", &["> git log", "git status"])
            }),
    )
}

fn zsh_utf8_invalido() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-utf8-invalido",
        "Zsh: una línea con UTF-8 inválido no rompe las sugerencias",
    )
    .explain(
        "Un historial real puede contener bytes que no son UTF-8 válido (por ejemplo, \
         algo pegado desde un archivo binario). Antes una sola línea así hacía fallar la \
         lectura de todo el historial y no aparecía ninguna sugerencia; ahora esa entrada \
         se omite y el resto funciona.",
    )
    .summary(
        "Sin sugerencias (y un error en pantalla)",
        "Sugerencias normales; la línea inválida se omite",
    )
    .history(b"git status\ngit log\necho \xff\xfe roto\ngit diff\n")
    .step(
        Step::keys("Escribe `git`", "git")
            .until("la lista", |s| s.shows_list("git"))
            .expect("aparecen las tres sugerencias", |s| {
                s.has_list("git", &["git diff", "git log", "git status"])
            }),
    )
}

/// How the adapters show the Zsh/Bash loop of the multi-line scenarios.
const LOOP_ROW: &str = "for i in 1 2 3; do ↵   echo $i ↵ done";

fn zsh_multilinea() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-multilinea",
        "Zsh: los comandos de varias líneas se sugieren completos y se ejecutan tal cual",
    )
    .explain(
        "Zsh guarda los comandos de varias líneas con una barra invertida al final de cada \
         línea. v0.1.6 leía cada línea como una entrada distinta y sugería fragmentos como \
         `for i in 1 2 3; do\\`: al aceptarlo y pulsar Enter, Zsh se quedaba esperando el \
         resto del bucle (`for>`). Ahora el historial se lee como Zsh lo escribe: el bucle \
         completo aparece en una sola fila, con ` ↵ ` donde había saltos de línea, se acepta \
         con sus saltos de línea reales y se ejecuta con la salida limpia.",
    )
    .summary(
        "El fragmento `for i in 1 2 3; do\\`; Zsh queda esperando (`for>`)",
        "El bucle en una fila con ` ↵ `; se acepta y se ejecuta completo",
    )
    .history("echo hola\nfor i in 1 2 3; do\\\n  echo $i\\\ndone\necho adios\n")
    .step(
        Step::keys("Escribe `for i`", "for i")
            .until("la lista", |s| s.shows_list("for i"))
            .expect("el bucle completo en una fila, con ` ↵ `", |s| {
                s.has_list("for i", &[LOOP_ROW])
            }),
    )
    .step(
        Step::keys("↓ resalta el bucle", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯ for i")),
    )
    .step(
        Step::keys("Enter lo acepta (no lo ejecuta)", ENTER)
            .until("el bucle en la línea", |s| {
                s.prompt_row("for i in 1 2 3; do").is_some()
            })
            .expect(
                "la línea contiene el bucle en tres líneas, sin lista",
                |s| loop_in_buffer(s, "for i in 1 2 3; do", "done"),
            ),
    )
    .step(
        Step::keys("Enter lo ejecuta", ENTER)
            .until("la salida del bucle", |s| {
                s.has_line("3") && s.ends_with_empty_prompt()
            })
            .expect("la salida `1 2 3` va justo debajo del bucle", |s| {
                loop_output_below(s, "for i in 1 2 3; do", &["echo $i", "done"])
            }),
    )
}

/// Whether the prompt with `first` is followed by one more line and `last`,
/// and nothing else (no list, no ` ↵ `).
fn loop_in_buffer(screen: &Screen, first: &str, last: &str) -> bool {
    screen.prompt_row(first).is_some_and(|row| {
        screen.below(row).len() == 2
            && screen.below(row)[1] == last
            && screen.last_row() == Some(row + 2)
            && !screen.contains("↵")
    })
}

/// Whether the loop starting with `first` and continuing with `rest` is
/// followed by the output `1 2 3` and an empty prompt.
fn loop_output_below(screen: &Screen, first: &str, rest: &[&str]) -> bool {
    let prompt = screen.prompt.trim_end();
    screen.prompt_row(first).is_some_and(|row| {
        let mut expected: Vec<&str> = rest.to_vec();
        expected.extend(["1", "2", "3", prompt]);
        screen.below(row) == expected
    }) && !screen.contains("↵")
}

fn zsh_no_ascii() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-no-ascii",
        "Zsh: acentos y CJK del historial se leen bien",
    )
    .explain(
        "Zsh guarda algunos bytes de los caracteres no ASCII «metafied» (precedidos de un \
         byte de escape). Antes esos bytes se leían tal cual: con un comando en japonés o \
         con `ă` en el historial el archivo dejaba de ser UTF-8 válido y no aparecía \
         ninguna sugerencia. Ahora se decodifican como lo hace Zsh.",
    )
    .summary(
        "Sin sugerencias y un error de UTF-8 en pantalla",
        "`echo 漢字テスト` y `echo ăla` correctos",
    )
    .history(zsh_history(&["echo 漢字テスト", "echo ăla", "echo niño"]))
    .step(
        Step::keys("Escribe `echo `", "echo ")
            .until("la lista", |s| s.shows_list("echo"))
            .expect("las tres entradas se ven correctamente", |s| {
                s.has_list("echo", &["echo niño", "echo ăla", "echo 漢字テスト"])
            }),
    )
}

/// A command wider than the 40-column windows of the truncation scenarios.
const LONG_DOCKER: &str =
    "docker run --rm -it -v \"$PWD:/work\" -w /work rust:1.88 cargo test --all-targets";

/// `LONG_DOCKER` as shown in a 40-column window: 36 columns and `…`.
fn long_docker_row() -> String {
    format!("{}…", &LONG_DOCKER[..36])
}

/// Whether every non-blank row fits in `cols - 1` columns.
fn rows_fit(screen: &Screen, cols: usize) -> bool {
    screen.rows.iter().all(|row| row.width() < cols)
}

fn zsh_largas() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-largas",
        "Zsh: las sugerencias largas se recortan con `…` al ancho de la ventana",
    )
    .explain(
        "Una sugerencia más ancha que la terminal ocupaba varias filas: la lista se \
         descuadraba y, en una ventana estrecha, empujaba el prompt hacia arriba. Ahora la \
         integración le pasa al binario el ancho disponible (`--display-width`, protocolo \
         v2) y cada sugerencia ocupa una sola fila, recortada con `…`. Al aceptarla se \
         inserta el comando completo, no su versión recortada.",
    )
    .summary(
        "La sugerencia larga se parte en varias filas",
        "Una fila por sugerencia, recortada con `…`",
    )
    .history(format!("{LONG_DOCKER}\ndocker ps -a\n"))
    .size(12, 40)
    .step(
        Step::keys("Escribe `docker` en una ventana de 40 columnas", "docker")
            .until("la lista", |s| s.shows_list("docker"))
            .expect(
                "dos filas: `docker ps -a` y la larga recortada con `…`",
                |s| {
                    s.list("docker")
                        .is_some_and(|list| list == ["docker ps -a".to_owned(), long_docker_row()])
                        && rows_fit(s, 40)
                },
            ),
    )
    .step(
        Step::keys("↑ resalta la larga y Tab la acepta", [UP, TAB].concat())
            .until("la línea con el comando", |s| {
                s.rows.concat().contains("rust:1.88")
            })
            .expect(
                "la línea contiene el comando completo, sin `…` ni lista",
                |s| s.rows.concat().contains(LONG_DOCKER) && !s.contains("…"),
            ),
    )
}

fn zsh_cjk() -> Scenario {
    let cjk = format!("echo {}", "漢字テスト".repeat(6));
    Scenario::new(
        Shell::Zsh,
        "zsh-cjk",
        "Zsh: CJK en UTF-8 sin «metafy», recortado por columnas",
    )
    .explain(
        "Los caracteres CJK ocupan dos columnas. En v0.1.6 la sugerencia larga se partía en \
         dos filas. Ahora el recorte cuenta columnas, no caracteres, y la fila cabe en 40 \
         columnas con `…`. Además, la línea está escrita en UTF-8 «crudo» (sin el «metafy» de \
         Zsh, como lo dejan otras herramientas): en `テ` (`e3 83 86`) aparece el byte de \
         escape de Zsh (`0x83`). Ahora que el historial se decodifica como lo escribe Zsh \
         (escenario anterior), estas líneas se detectan y se conservan tal cual en vez de \
         decodificarse mal.",
    )
    .summary(
        "La sugerencia CJK se parte en dos filas",
        "`echo 漢字テスト…` en una fila de 36 columnas",
    )
    .history(format!("echo テスト\n{cjk}\n"))
    .size(12, 40)
    .step(
        Step::keys("Escribe `echo ` en una ventana de 40 columnas", "echo ")
            .until("la lista", |s| s.shows_list("echo "))
            .expect(
                "las dos entradas; la larga cortada por ancho con `…`",
                |s| {
                    let row = format!("echo {}…", "漢字テスト".repeat(3));
                    s.has_list("echo ", &[&row, "echo テスト"]) && rows_fit(s, 40)
                },
            ),
    )
}

fn zsh_ventana_baja() -> Scenario {
    let history: String = (1..=12).map(|n| format!("echo fila_{n:02}\n")).collect();
    Scenario::new(
        Shell::Zsh,
        "zsh-ventana-baja",
        "Zsh: en una ventana baja la lista cabe en pantalla y se desplaza con la selección",
    )
    .explain(
        "Con `max_suggestions = 10` y una ventana de 8 filas no caben diez sugerencias bajo \
         el prompt. v0.1.6 las dibujaba igualmente: Zsh cortaba la lista con `<....` y, al \
         pulsar ↑, la sugerencia resaltada (la más antigua) quedaba fuera de la pantalla, sin \
         ningún `❯` visible. Ahora la lista se limita a las filas libres bajo el prompt y se \
         desplaza para que la sugerencia resaltada siempre se vea.",
    )
    .summary(
        "Lista cortada con `<....`; la selección queda fuera de la vista",
        "7 filas visibles que se desplazan con ↑/↓",
    )
    .history(history)
    .config("max_suggestions = 10\n")
    .size(8, 60)
    .step(
        Step::keys("Escribe `echo fila`", "echo fila")
            .until("la lista", |s| s.shows_list("echo fila"))
            .expect(
                "el prompt sigue arriba y debajo caben las 7 más recientes",
                |s| {
                    s.prompt_row("echo fila") == Some(0)
                        && list_is(s, "echo fila", &numbered("echo fila_", 12, 6, None))
                },
            ),
    )
    .step(
        Step::keys("↑ salta a la sugerencia más antigua", UP)
            .until("la selección", |s| s.contains("❯"))
            .expect(
                "la lista se desplaza para mostrar `echo fila_03` resaltada",
                |s| {
                    s.prompt_row("echo fila") == Some(0)
                        && list_is(s, "echo fila", &numbered("echo fila_", 9, 3, Some(3)))
                },
            ),
    )
}

/// `{prefix}{n:02}` from `newest` down to `oldest`, with `❯ ` before
/// `highlighted`.
fn numbered(prefix: &str, newest: u32, oldest: u32, highlighted: Option<u32>) -> Vec<String> {
    (oldest..=newest)
        .rev()
        .map(|n| {
            let marker = if highlighted == Some(n) { "❯ " } else { "" };
            format!("{marker}{prefix}{n:02}")
        })
        .collect()
}

/// Whether the list below the prompt with `buffer` is exactly `items`.
fn list_is(screen: &Screen, buffer: &str, items: &[String]) -> bool {
    screen
        .list(buffer)
        .is_some_and(|list| list.as_slice() == items)
}

fn zsh_fuzzy() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-fuzzy",
        "Zsh: búsqueda difusa con `matching = \"fuzzy\"`",
    )
    .explain(
        "Nuevo modo de búsqueda: con `matching = \"fuzzy\"` basta con escribir algunas letras \
         en orden (`gco` → `git checkout main`), y las mejores coincidencias van primero. \
         v0.1.6 no conoce ese valor: lo ignora en silencio y, con la búsqueda por prefijo, \
         `gco` no encuentra nada.",
    )
    .summary(
        "No reconoce `fuzzy`: `gco` no sugiere nada",
        "`gco` sugiere `git checkout main`",
    )
    .history("git status\ngit checkout main\nls -la\n")
    .config("matching = \"fuzzy\"\n")
    .step(
        Step::keys("Escribe `gco`", "gco")
            .until("la lista", |s| s.shows_list("gco"))
            .expect("se sugiere `git checkout main`", |s| {
                s.has_list("gco", &["git checkout main"])
            }),
    )
    .step(
        Step::keys("↓ y Tab aceptan la sugerencia", [DOWN, TAB].concat())
            .until("la línea aceptada", |s| {
                s.prompt_row("git checkout main").is_some()
            })
            .expect("la línea contiene `git checkout main`", |s| {
                s.without_list("git checkout main")
            }),
    )
}

fn bash_enter_acepta() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-enter-acepta",
        "Bash: Enter acepta sin ejecutar; el segundo Enter ejecuta limpio",
    )
    .explain(
        "Antes, en Bash, Enter sobre una sugerencia resaltada la ejecutaba directamente, \
         sin opción de revisarla o editarla. Ahora la acepta en la línea (igual que en Zsh) \
         y la lista desaparece; un segundo Enter la ejecuta, con la salida limpia.",
    )
    .summary(
        "Enter ejecuta la sugerencia inmediatamente",
        "Enter la pone en la línea; otro Enter la ejecuta",
    )
    .history("echo compilado --debug\necho compilado --release\n")
    .step(
        Step::keys("Escribe `echo compilado`", "echo compilado")
            .until("la lista", |s| s.shows_list("echo compilado")),
    )
    .step(
        Step::keys("↓ resalta (y previsualiza) la más reciente", DOWN)
            .until("la sugerencia resaltada", |s| {
                s.contains("❯ echo compilado --release")
            }),
    )
    .step(
        Step::keys("Enter acepta la sugerencia", ENTER)
            .until("la línea aceptada", |s| {
                s.prompt_row("echo compilado --release").is_some()
            })
            .expect(
                "la línea contiene la sugerencia, sin ejecutarla ni lista",
                |s| {
                    s.without_list("echo compilado --release") && !s.has_line("compilado --release")
                },
            ),
    )
    .step(
        Step::keys("Enter de nuevo ejecuta", ENTER)
            .until("la salida", |s| s.has_line("compilado --release"))
            .expect("la salida va justo debajo y no queda lista", |s| {
                output_right_below(s, "echo compilado --release", "compilado --release")
                    && !s.contains("--debug")
            }),
    )
}

fn bash_salida_limpia() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-salida-limpia",
        "Bash: la salida no se mezcla con la lista",
    )
    .explain(
        "Antes la primera fila de la lista podía quedarse en pantalla encima de la salida \
         del comando ejecutado. Ahora la lista se borra antes de ejecutar, también con \
         Ctrl-C, Ctrl-G y Enter en una línea vacía.",
    )
    .summary("Restos de la lista junto a la salida", "Salida limpia")
    .history("echo compilado --debug\necho compilado --release\n")
    .step(
        Step::keys("Escribe `echo compilado`", "echo compilado")
            .until("la lista", |s| s.shows_list("echo compilado")),
    )
    .step(
        Step::keys("Enter ejecuta lo escrito", ENTER)
            .until("la salida", |s| s.has_line("compilado"))
            .expect(
                "la salida va justo debajo y no queda ninguna sugerencia",
                |s| {
                    output_right_below(s, "echo compilado", "compilado")
                        && !s.contains("--debug")
                        && !s.contains("--release")
                },
            ),
    )
}

fn bash_abajo() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-abajo",
        "Bash: la lista se ve aunque el prompt esté en la última fila",
    )
    .explain(
        "Cuando el prompt está en la última fila de la terminal no hay sitio debajo para \
         la lista. Antes se dibujaba fuera de la pantalla (o corrompía el prompt); ahora la \
         terminal se desplaza lo necesario para que la lista sea visible.",
    )
    .summary(
        "La lista no se ve",
        "La terminal se desplaza y la lista se ve",
    )
    .history("git status\ngit log\ngit diff\n")
    .size(8, 80)
    .step(
        Step::keys(
            "Llena la pantalla para que el prompt quede abajo",
            "for i in 1 2 3 4 5 6 7 8 9 10; do echo fila$i; done\r",
        )
        .until("el prompt en la última fila", |s| {
            s.has_line("fila10") && s.rows.last().is_some_and(|row| row == "demo$")
        }),
    )
    .step(
        Step::keys("Escribe `git`", "git")
            .until("la lista", |s| s.shows_list("git"))
            .expect("las tres sugerencias se ven bajo el prompt", |s| {
                s.has_list("git", &["git diff", "git log", "git status"])
            }),
    )
}

fn bash_no_ascii() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-no-ascii",
        "Bash: escribir `ñ` actualiza la lista",
    )
    .explain(
        "Antes solo los caracteres ASCII imprimibles estaban enlazados para refrescar la \
         lista, así que al escribir `ñ`, `é` o `ü` la lista seguía mostrando sugerencias \
         del texto anterior. Ahora la entrada no ASCII también la actualiza (en locales \
         UTF-8).",
    )
    .summary(
        "La lista no cambia al escribir `ñ`",
        "Solo queda `echo niño`",
    )
    .history("echo nimbus\necho niño\n")
    .step(
        Step::keys("Escribe `echo ni`", "echo ni").until("la lista", |s| {
            s.has_list("echo ni", &["echo niño", "echo nimbus"])
        }),
    )
    .step(
        Step::keys("Escribe `ñ`", "ñ")
            .until("la línea con `ñ`", |s| s.prompt_row("echo niñ").is_some())
            .expect("solo se sugiere `echo niño`", |s| {
                s.has_list("echo niñ", &["echo niño"])
            }),
    )
}

fn bash_largas() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-largas",
        "Bash: las sugerencias largas se recortan con `…` al ancho de la terminal",
    )
    .explain(
        "Una sugerencia más ancha que la terminal ocupaba varias filas y desplazaba o \
         descuadraba la lista. Ahora cada sugerencia ocupa una sola fila, recortada con `…` \
         al ancho de la terminal (protocolo v2, `--display-width`).",
    )
    .summary(
        "Una sugerencia larga ocupa varias filas",
        "Una fila por sugerencia, recortada con `…`",
    )
    .history(
        "docker run --rm -it -v \"$PWD:/work\" -w /work -e RUST_BACKTRACE=1 \
         rust:1.88 cargo test --all-targets --locked\n\
         docker ps -a\n",
    )
    .size(12, 60)
    .step(
        Step::keys("Escribe `docker`", "docker")
            .until("la lista", |s| s.shows_list("docker"))
            .expect(
                "dos filas, una por sugerencia; la larga acaba en `…`",
                |s| {
                    s.list("docker").is_some_and(|list| {
                        list.len() == 2
                            && list[0] == "docker ps -a"
                            && list[1].starts_with("docker run --rm")
                            && list[1].ends_with('…')
                    }) && rows_fit(s, 60)
                },
            ),
    )
}

fn bash_cjk() -> Scenario {
    let long = format!("echo 漢字 {}", "東京都庁".repeat(6));
    Scenario::new(
        Shell::Bash,
        "bash-cjk",
        "Bash: caracteres anchos (CJK) en una ventana estrecha",
    )
    .explain(
        "Los caracteres CJK ocupan dos columnas. v0.1.6 los contaba como uno, así que en una \
         ventana de 40 columnas la sugerencia larga se salía de la fila y descolocaba la \
         lista. Ahora el recorte se hace por ancho en pantalla: cada fila cabe en 39 \
         columnas y termina en `…`.",
    )
    .summary(
        "La sugerencia CJK desborda la fila",
        "Cortada por columnas, con `…`",
    )
    .history(format!("echo 漢字テスト\n{long}\n"))
    .size(12, 40)
    .step(
        Step::keys("Escribe `echo 漢` en una ventana de 40 columnas", "echo 漢")
            .until("la lista", |s| s.shows_list("echo 漢"))
            .expect(
                "dos filas que caben en 39 columnas; la larga con `…`",
                |s| {
                    s.has_list(
                        "echo 漢",
                        &["echo 漢字 東京都庁東京都庁東京都庁東…", "echo 漢字テスト"],
                    ) && rows_fit(s, 40)
                },
            ),
    )
}

fn bash_max_sugerencias() -> Scenario {
    let history: String = (1..=12).map(|n| format!("git rama-{n:02}\n")).collect();
    Scenario::new(
        Shell::Bash,
        "bash-max-sugerencias",
        "Bash: cambiar `max_suggestions` se aplica sin volver a cargar la integración",
    )
    .explain(
        "v0.1.6 fijaba en Bash el número de filas de la lista (`_RRSREADLINE_SLOTS`) con el \
         `max_suggestions` que había al cargar la integración, así que cambiar el archivo de \
         configuración no tenía efecto hasta abrir otra shell. Ahora la lista se dibuja con \
         las filas que necesita en cada consulta: el nuevo límite se aplica en la siguiente \
         pulsación.",
    )
    .summary(
        "Sigue mostrando 2 filas hasta abrir otra shell",
        "La lista pasa de 2 a 6 filas al momento",
    )
    .history(history)
    .config("max_suggestions = 2\n")
    .size(16, 80)
    .step(
        Step::keys("Escribe `git` con `max_suggestions = 2`", "git")
            .until("la lista", |s| s.shows_list("git"))
            .expect("dos sugerencias", |s| {
                s.has_list("git", &["git rama-12", "git rama-11"])
            }),
    )
    .step(
        Step::keys("Ctrl-C cancela la línea", CTRL_C)
            .until("el prompt vacío", Screen::ends_with_empty_prompt),
    )
    .step(
        Step::keys(
            "Cambia la configuración desde la propia shell",
            "echo 'max_suggestions = 6' > ~/.config/rrsreadline/config.toml\r",
        )
        .until("el prompt vacío", |s| {
            s.prompt_row("echo 'max_suggestions = 6' > ~/.config/rrsreadline/config.toml")
                .is_some()
                && s.ends_with_empty_prompt()
        }),
    )
    .step(
        Step::keys("Escribe `git` otra vez", "git")
            .until("la lista", |s| s.shows_list("git"))
            .expect("seis sugerencias, sin reiniciar la shell", |s| {
                list_is(s, "git", &numbered("git rama-", 12, 7, None))
            }),
    )
}

fn bash_desplazamiento() -> Scenario {
    let history: String = (0..10).map(|n| format!("echo fila_{n:02}\n")).collect();
    Scenario::new(
        Shell::Bash,
        "bash-desplazamiento",
        "Bash: en una ventana de 6 filas la lista sigue a la selección",
    )
    .explain(
        "Con diez sugerencias y solo cinco filas libres bajo el prompt, v0.1.6 dibujaba las \
         diez filas bajando el cursor: al llegar al final de la ventana cada fila se escribía \
         encima de la anterior, así que la lista se veía incompleta y desordenada (`echo \
         fila_00` justo después de `echo fila_06`). Ahora se muestran las filas que caben y la ventana de la \
         lista se desplaza con la selección (↑ desde la primera salta a la más antigua).",
    )
    .summary(
        "Lista incompleta y desordenada",
        "5 filas visibles que siguen a la selección",
    )
    .history(history)
    .size(6, 60)
    .step(
        Step::keys("Escribe `echo fila`", "echo fila")
            .until("la lista", |s| s.shows_list("echo fila"))
            .expect("el prompt arriba y las 5 más recientes debajo", |s| {
                s.prompt_row("echo fila") == Some(0)
                    && list_is(s, "echo fila", &numbered("echo fila_", 9, 5, None))
            }),
    )
    .step(
        Step::keys("↑ salta a la más antigua (y la previsualiza)", UP)
            .until("la selección", |s| s.contains("❯"))
            .expect("la lista se desplaza: `echo fila_00` resaltada y visible", |s| {
                s.prompt_row("echo fila_00") == Some(0)
                    && list_is(s, "echo fila_00", &numbered("echo fila_", 4, 0, Some(0)))
            }),
    )
}

fn bash_multilinea() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-multilinea",
        "Bash: comandos de varias líneas de un historial con marcas de tiempo",
    )
    .explain(
        "Con `HISTTIMEFORMAT` y `shopt -s cmdhist lithist`, Bash escribe cada entrada tras una \
         línea `#<segundos>` y guarda los comandos de varias líneas tal cual, hasta la \
         siguiente marca. v0.1.6 leía línea a línea y sugería fragmentos sueltos. Ahora cada \
         entrada se agrupa como lo hace Bash: el bucle aparece en una fila con ` ↵ `, se \
         previsualiza y acepta con sus saltos de línea reales y se ejecuta limpio.",
    )
    .summary(
        "Sugiere el fragmento `for i in 1 2 3; do`",
        "El bucle completo con ` ↵ `; se ejecuta tal cual",
    )
    .history(
        "#1700000000\necho hola\n#1700000001\nfor i in 1 2 3; do\n  echo $i\ndone\n\
         #1700000002\necho adios\n",
    )
    .step(
        Step::keys("Escribe `for`", "for")
            .until("la lista", |s| s.shows_list("for"))
            .expect("el bucle completo en una fila, con ` ↵ `", |s| {
                s.has_list("for", &[LOOP_ROW])
            }),
    )
    .step(
        Step::keys("↓ lo resalta y lo previsualiza en la línea", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯")),
    )
    .step(
        Step::keys("Enter lo acepta (no lo ejecuta)", ENTER)
            .until("la lista oculta", |s| !s.contains("❯"))
            .expect(
                "la línea contiene el bucle en tres líneas, sin lista",
                |s| loop_in_buffer(s, "for i in 1 2 3; do", "done"),
            ),
    )
    .step(
        Step::keys("Enter lo ejecuta", ENTER)
            .until("la salida del bucle", |s| {
                s.has_line("3") && s.ends_with_empty_prompt()
            })
            .expect("la salida `1 2 3` va justo debajo del bucle", |s| {
                loop_output_below(s, "for i in 1 2 3; do", &["echo $i", "done"])
            }),
    )
}

fn bash_vi() -> Scenario {
    Scenario::new(Shell::Bash, "bash-vi", "Bash: modo vi (`set -o vi`)")
        .explain(
            "Con `set -o vi`, en v0.1.6 la lista aparecía pero Escape fallaba \
         (`bash_execute_unix_command: cannot find keymap for command`), dejaba restos de la \
         lista y no pasaba a modo comando: `x` y `k` se escribían como texto. Ahora la lista \
         funciona en modo inserción; Escape la oculta y pasa a modo comando, donde \
         `x` y `k` hacen lo de siempre (borrar un carácter, historial nativo).",
        )
        .summary(
            "Escape da un error; `x` y `k` se escriben como texto",
            "Lista en modo inserción; Escape, `x` y `k` nativos",
        )
        .prelude("set -o vi\nHISTIGNORE='printf*'")
        .epilogue("history -c; history -r ~/.bash_history")
        .history("echo uno\necho dos\necho tres\n")
        .step(
            Step::keys("Escribe `echo` (modo inserción)", "echo")
                .until("la lista", |s| s.shows_list("echo"))
                .expect("la lista aparece en modo inserción", |s| {
                    s.has_list("echo", &["echo tres", "echo dos", "echo uno"])
                }),
        )
        .step(
            Step::keys("Escape pasa a modo comando", ESCAPE)
                .pause(900)
                .expect("la lista se oculta y la línea no cambia", |s| {
                    s.without_list("echo")
                }),
        )
        .step(
            Step::keys("`x` borra el carácter bajo el cursor", "x")
                .until("la línea editada", |s| s.prompt_row("ech").is_some())
                .expect("queda `ech`, sin lista", |s| s.without_list("ech")),
        )
        .step(
            Step::keys("`k` recorre el historial nativo", "k")
                .until("la entrada anterior", |s| {
                    s.prompt_row("echo tres").is_some()
                })
                .expect("la línea muestra `echo tres`, sin lista", |s| {
                    s.without_list("echo tres") && !s.contains("❯")
                }),
        )
}

fn bash_fuzzy() -> Scenario {
    Scenario::new(
        Shell::Bash,
        "bash-fuzzy",
        "Bash: búsqueda difusa con `matching = \"fuzzy\"`",
    )
    .explain(
        "El mismo modo difuso en Bash: `gco` encuentra `git checkout main`. v0.1.6 ignora \
         `matching = \"fuzzy\"` y no sugiere nada.",
    )
    .summary(
        "No reconoce `fuzzy`: `gco` no sugiere nada",
        "`gco` sugiere `git checkout main`",
    )
    .history("git status\ngit checkout main\nls -la\n")
    .config("matching = \"fuzzy\"\n")
    .step(
        Step::keys("Escribe `gco`", "gco")
            .until("la lista", |s| s.shows_list("gco"))
            .expect("se sugiere `git checkout main`", |s| {
                s.has_list("gco", &["git checkout main"])
            }),
    )
    .step(
        Step::keys("↓ y Enter aceptan la sugerencia", [DOWN, ENTER].concat())
            .until("la línea aceptada", |s| {
                s.without_list("git checkout main")
            })
            .expect(
                "la línea contiene `git checkout main`, sin ejecutarla",
                |s| s.without_list("git checkout main"),
            ),
    )
}

/// Formats commands as a Fish history file, oldest first; `\n` inside a
/// command must already be escaped as Fish does (`\\n`).
fn fish_history(commands: &[&str]) -> String {
    commands
        .iter()
        .zip(1_700_000_000..)
        .map(|(command, when)| format!("- cmd: {command}\n  when: {when}\n"))
        .collect()
}

fn fish_lista() -> Scenario {
    Scenario::new(
        Shell::Fish,
        "fish-lista",
        "Fish: lista de sugerencias mientras escribes; Enter acepta y otro Enter ejecuta",
    )
    .explain(
        "Nuevo adaptador para fish 4.0 o posterior (`rrsreadline init fish | source`), que \
         lee `fish_history`. La lista aparece bajo la línea mientras escribes y sustituye a \
         las autosugerencias de fish; ↑/↓ la recorren, Enter acepta la sugerencia sin \
         ejecutarla y un segundo Enter ejecuta el comando con la salida limpia.",
    )
    .summary("No existe", "Lista, aceptar con Enter y salida limpia")
    .after_only()
    .history(fish_history(&[
        "echo compilado --debug",
        "echo compilado --release",
    ]))
    .step(
        Step::keys("Escribe `echo compilado`", "echo compilado")
            .until("la lista", |s| s.shows_list("echo compilado"))
            .expect(
                "aparecen las dos sugerencias, la más reciente primero",
                |s| {
                    s.has_list(
                        "echo compilado",
                        &["echo compilado --release", "echo compilado --debug"],
                    )
                },
            ),
    )
    .step(
        Step::keys("↓ resalta la más reciente", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯")),
    )
    .step(
        Step::keys("Enter acepta la sugerencia", ENTER)
            .until("la línea aceptada", |s| {
                s.prompt_row("echo compilado --release").is_some()
            })
            .expect(
                "la línea contiene la sugerencia, sin ejecutarla ni lista",
                |s| s.without_list("echo compilado --release"),
            ),
    )
    .step(
        Step::keys("Enter de nuevo ejecuta", ENTER)
            .until("la salida", |s| s.has_line("compilado --release"))
            .expect("la salida va justo debajo y no queda lista", |s| {
                output_right_below(s, "echo compilado --release", "compilado --release")
                    && !s.contains("--debug")
            }),
    )
}

fn fish_multilinea() -> Scenario {
    let row = "for i in 1 2 3 ↵     echo $i ↵ end";
    Scenario::new(
        Shell::Fish,
        "fish-multilinea",
        "Fish: bucles `for … end` en una fila con ` ↵ `",
    )
    .explain(
        "Fish guarda los comandos de varias líneas en una sola entrada con `\\n` escapados. \
         La lista los muestra en una fila con ` ↵ `, al aceptarlos se insertan con sus \
         saltos de línea reales y se ejecutan tal cual.",
    )
    .summary(
        "No existe",
        "El bucle en una fila; se acepta y ejecuta completo",
    )
    .after_only()
    .history(fish_history(&[
        "echo hola",
        "for i in 1 2 3\\n    echo $i\\nend",
    ]))
    .step(
        Step::keys("Escribe `for i`", "for i")
            .until("la lista", |s| s.shows_list("for i"))
            .expect("el bucle completo en una fila, con ` ↵ `", |s| {
                s.has_list("for i", &[row])
            }),
    )
    .step(
        Step::keys("↓ resalta el bucle", DOWN)
            .until("la sugerencia resaltada", |s| s.contains("❯")),
    )
    .step(
        Step::keys("Enter lo acepta (no lo ejecuta)", ENTER)
            .until("el bucle en la línea", |s| {
                s.prompt_row("for i in 1 2 3").is_some()
            })
            .expect(
                "la línea contiene el bucle en tres líneas, sin lista",
                |s| loop_in_buffer(s, "for i in 1 2 3", "end"),
            ),
    )
    .step(
        Step::keys("Enter lo ejecuta", ENTER)
            .until("la salida del bucle", |s| {
                s.has_line("3") && s.ends_with_empty_prompt()
            })
            .expect("la salida `1 2 3` va justo debajo del bucle", |s| {
                loop_output_below(s, "for i in 1 2 3", &["echo $i", "end"])
            }),
    )
}

fn fish_largas() -> Scenario {
    Scenario::new(
        Shell::Fish,
        "fish-largas",
        "Fish: sugerencias largas y CJK recortadas a 40 columnas",
    )
    .explain(
        "Como en Zsh y Bash, cada sugerencia ocupa una fila recortada con `…` según su \
         ancho en pantalla (los caracteres CJK cuentan dos columnas), y aceptar inserta el \
         comando completo.",
    )
    .summary("No existe", "Una fila por sugerencia, cortada por columnas")
    .after_only()
    .history(fish_history(&[
        LONG_DOCKER,
        "docker ps -a",
        "docker run 漢字テスト漢字テスト漢字テスト漢字テスト漢字テスト",
    ]))
    .size(12, 40)
    .step(
        Step::keys("Escribe `docker` en una ventana de 40 columnas", "docker")
            .until("la lista", |s| s.shows_list("docker"))
            .expect(
                "tres filas que caben en 39 columnas, las largas con `…`",
                |s| {
                    let cjk = format!("docker run {}漢字…", "漢字テスト".repeat(2));
                    s.list("docker").is_some_and(|list| {
                        list == [cjk, "docker ps -a".to_owned(), long_docker_row()]
                    }) && rows_fit(s, 40)
                },
            ),
    )
    .step(
        Step::keys(
            "↑ resalta la más antigua y Tab la acepta",
            [UP, TAB].concat(),
        )
        .until("la línea con el comando", |s| {
            s.rows.concat().contains("rust:1.88")
        })
        .expect(
            "la línea contiene el comando completo, sin `…` ni lista",
            |s| s.rows.concat().contains(LONG_DOCKER) && !s.contains("…"),
        ),
    )
}

/// One million history lines: everyday commands with numbers, so almost
/// every line is distinct.
fn million_lines() -> Vec<u8> {
    use std::fmt::Write as _;
    const TEMPLATES: [&str; 8] = [
        "git commit -m 'cambio {}'",
        "cargo test --test prueba_{}",
        "cd ~/proyectos/app-{}",
        "docker logs -f servicio-{}",
        "git checkout rama-{}",
        "make objetivo-{}",
        "ssh servidor-{}.local",
        "vim notas/{}.md",
    ];
    let mut text = String::with_capacity(30_000_000);
    for n in 0..1_000_000usize {
        let template = TEMPLATES[n % TEMPLATES.len()];
        let _ = writeln!(text, "{}", template.replace("{}", &n.to_string()));
    }
    text.into_bytes()
}

fn cli_rendimiento() -> Scenario {
    Scenario::new(
        Shell::Cli,
        "cli-rendimiento",
        "Núcleo: `suggest` mucho más rápido con un historial de un millón de líneas",
    )
    .explain(
        "La integración ejecuta `rrsreadline suggest` en cada pulsación, así que su tiempo se \
         nota al escribir. v0.1.6 leía y decodificaba el historial entero en cada llamada. \
         Ahora el archivo se lee hacia atrás por bloques y la búsqueda se detiene en cuanto \
         tiene `max_suggestions` resultados (prefijo y contiene), con comparaciones sin \
         reservar memoria. Cada comando se ejecuta 9 veces y se muestra la mediana; incluye \
         arrancar el proceso.",
    )
    .summary(
        "Lee el millón de líneas en cada pulsación",
        "Se detiene al llenar la lista: varias veces más rápido",
    )
    .generated_history(
        "Historial sintético de 1 000 000 de líneas (unos 28 MB), generado al ejecutar el \
         escenario: `git commit -m 'cambio N'`, `cargo test --test prueba_N`, \
         `cd ~/proyectos/app-N`, `docker logs -f servicio-N`, `git checkout rama-N`, \
         `make objetivo-N`, `ssh servidor-N.local` y `vim notas/N.md`, con N de 0 a 999 999.",
        million_lines,
    )
    .step(
        Step::run(
            "Sugerencias para `git c` (una pulsación típica)",
            &["suggest", "git c"],
        )
        .timed(9)
        .expect_versus(
            "al menos 5 veces más rápido que la otra versión",
            |this, other| faster(this, other, 5.0),
        ),
    )
    .step(
        Step::run(
            "Una búsqueda sin resultados (hay que leer todo el archivo)",
            &["suggest", "no-existe"],
        )
        .timed(9)
        .expect_versus("más rápido que la otra versión", |this, other| {
            faster(this, other, 1.5)
        }),
    )
}

/// Whether the median time of `this` is at least `factor` times smaller
/// than that of `other`.
fn faster(this: &Screen, other: &Screen, factor: f64) -> bool {
    match (this.median_ms(), other.median_ms()) {
        (Some(this), Some(other)) => this * factor <= other,
        _ => false,
    }
}

fn cli_pipe_cerrado() -> Scenario {
    Scenario::new(
        Shell::Cli,
        "cli-pipe-cerrado",
        "CLI: una tubería cerrada ya no provoca un pánico",
    )
    .explain(
        "Si quien lee la salida termina antes (`| head -1`, `| grep -q`, …), escribir en la \
         tubería falla con «Broken pipe». v0.1.6 terminaba entonces con un pánico de Rust y \
         código 101; ahora una salida cerrada se trata como un final normal (código 0). \
         v0.1.6 no tiene `doctor`, así que el primer paso lo muestra con `suggest`, \
         ejecutado con la salida conectada a una tubería que ya nadie lee para que el \
         resultado no dependa de la velocidad de `head`.",
    )
    .summary(
        "Pánico «Broken pipe» y código 101",
        "Termina sin error (código 0)",
    )
    .history("git status\ngit log\ngit diff\n")
    .step(
        Step::run("`suggest` con la salida cerrada", &["suggest", "git"])
            .closed_stdout()
            .expect("termina con código 0 y sin pánico", |s| {
                s.exit_code() == Some(0) && !s.contains("panicked")
            }),
    )
    .step(
        Step::sh(
            "`doctor | head -1` de verdad (con el código de salida de `rrsreadline`)",
            "{ rrsreadline doctor --shell zsh; echo \"código de rrsreadline: $?\" >&2; } | head -1",
        )
        .expect("la primera línea del diagnóstico y código 0", |s| {
            s.rows
                .get(1)
                .is_some_and(|row| row.starts_with("rrsreadline "))
                && s.has_line("código de rrsreadline: 0")
        }),
    )
}

fn cli_protocolo_v2() -> Scenario {
    Scenario::new(
        Shell::Cli,
        "cli-protocolo-v2",
        "Núcleo: protocolo v2 de `suggest` (`--null`, `--display-width`)",
    )
    .explain(
        "Las integraciones piden ahora `suggest --null --display-width N`: cada registro es el \
         comando tal cual, un separador `0x1F` (aquí `␟`) y su versión para mostrar en una \
         fila de como mucho N columnas (saltos de línea como ` ↵ `, recorte con `…`), \
         terminado en NUL (aquí `␀`). Así los comandos de varias líneas se pueden sugerir (el \
         comando conserva su salto de línea real, por eso ocupa dos líneas abajo) y la shell \
         no tiene que medir anchos. Sin estas opciones la salida es la de siempre \
         (una línea por sugerencia, sin entradas de varias líneas).",
    )
    .summary("No existe", "Comando, `␟`, versión de N columnas y `␀`")
    .after_only()
    .history(
        "echo línea uno\\\necho línea dos\n\
         echo 漢字テスト漢字テスト\n\
         echo una sugerencia bastante larga\n",
    )
    .step(
        Step::run("Salida clásica", &["suggest", "echo"])
            .expect("una línea por sugerencia, sin la de varias líneas", |s| {
                s.has_line("echo una sugerencia bastante larga") && !s.contains("línea dos")
            }),
    )
    .step(
        Step::run(
            "Protocolo v2 con 20 columnas",
            &["suggest", "--null", "--display-width", "20", "echo"],
        )
        .expect(
            "cada registro con `␟`, su versión recortada y `␀`",
            |s| {
                s.has_line("echo una sugerencia bastante larga␟echo una sugerencia…␀")
                    && s.contains("echo 漢字テスト漢字テスト␟echo 漢字テスト漢字…␀")
                    && s.contains("␟echo línea uno ↵ ec…␀")
            },
        ),
    )
}

fn cli_doctor() -> Scenario {
    Scenario::new(Shell::Cli, "cli-doctor", "CLI: `rrsreadline doctor`")
        .explain(
            "Nuevo comando de diagnóstico: muestra el archivo de configuración y sus avisos \
             (claves desconocidas, valores inválidos), la configuración efectiva, el historial \
             que se usa con su número de entradas y si el locale es UTF-8. Termina con código 1 \
             si encuentra errores.",
        )
        .summary(
            "No existe",
            "Diagnóstico de configuración, historial y locale",
        )
        .history("git status\ngit log\n")
        .config("max_suggestions = 5\nmatchng = \"contains\"\n")
        .after_only()
        .step(
            Step::run("Diagnóstico", &["doctor", "--shell", "zsh"]).expect(
                "informa del historial y avisa de la clave desconocida",
                |s| s.contains(".zsh_history") && s.contains("matchng"),
            ),
        )
}

fn cli_utf8_invalido() -> Scenario {
    Scenario::new(
        Shell::Cli,
        "cli-utf8-invalido",
        "CLI: `suggest` con una línea UTF-8 inválida",
    )
    .explain(
        "La misma mejora que en Zsh, vista desde la línea de comandos: antes `suggest` \
         terminaba con un error por una sola línea inválida; ahora la omite y devuelve el \
         resto.",
    )
    .summary(
        "Error y código de salida 1",
        "Sugerencias y código de salida 0",
    )
    .history(b"git status\ngit log\necho \xff\xfe roto\ngit diff\n")
    .step(
        Step::run("Pide sugerencias para `git`", &["suggest", "git"]).expect(
            "devuelve las tres sugerencias sin error",
            |s| {
                s.has_line("git diff")
                    && s.has_line("git status")
                    && s.has_line("(código de salida: 0)")
            },
        ),
    )
}

/// Whether `output` is on the row right below the prompt with `command`,
/// followed by an empty prompt.
fn output_right_below(screen: &Screen, command: &str, output: &str) -> bool {
    screen.prompt_row(command).is_some_and(|row| {
        screen.row_after(row) == Some(output)
            && screen
                .row_after(row + 1)
                .is_some_and(|next| next == screen.prompt.trim_end())
    })
}

/// Writes entries the way Zsh stores them: bytes `0x83..=0xa2` are
/// "metafied" as `0x83` followed by the byte XOR `0x20`.
fn zsh_history(entries: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for entry in entries {
        for &byte in entry.as_bytes() {
            if (0x83..=0xa2).contains(&byte) {
                bytes.push(0x83);
                bytes.push(byte ^ 0x20);
            } else {
                bytes.push(byte);
            }
        }
        bytes.push(b'\n');
    }
    bytes
}
