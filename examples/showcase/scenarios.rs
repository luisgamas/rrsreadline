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
//! - a shell: [`Shell::Zsh`] or [`Shell::Bash`] (a real shell in a
//!   pseudo-terminal, prompt `demo% ` / `demo$ `) or [`Shell::Cli`] (each
//!   step runs the binary with arguments);
//! - a history fixture (`history`, raw bytes written to `~/.zsh_history` or
//!   `~/.bash_history` of a temporary `HOME`), and optionally a
//!   configuration file (`config`), environment variables (`env`), a window
//!   size (`size`, default 12x80) and shell code to run before or after the
//!   integration is loaded (`prelude`, `epilogue`);
//! - `after_only()` when the "before" binary does not have the feature, so
//!   its panels show "No disponible";
//! - steps. Each step sends keys (`Step::keys`) or runs a command
//!   (`Step::run`), waits for the screen (`until`, default: until the
//!   terminal is quiet; `pause` for timed keys such as Escape) and may state
//!   the improvement it demonstrates (`expect`). The "after" binary must
//!   satisfy every `expect`; the summary marks the scenario ✅ when it does
//!   and the "before" binary fails at least one of them.
//!
//! Checks receive a [`Screen`] (rendered rows plus helpers such as
//! `prompt_row`, `list`, `has_list`, `without_list`, `has_line`). Waiting
//! never fails: when a condition is not reached the screen is captured as it
//! is, so scenarios must not rely on the "before" binary responding.
//!
//! Run a single scenario while writing it:
//! `cargo run --example showcase -- --before OLD --after NEW --only my-id`
//! and read `target/showcase/screens.txt`.

use crate::model::keys::{APP_DOWN, APP_UP, BACKSPACE, CTRL_C, DOWN, ENTER};
use crate::model::{Scenario, Screen, Shell, Step};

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
        zsh_multilinea(),
        zsh_no_ascii(),
        // Bash
        bash_enter_acepta(),
        bash_salida_limpia(),
        bash_abajo(),
        bash_no_ascii(),
        bash_largas(),
        // CLI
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

fn zsh_multilinea() -> Scenario {
    Scenario::new(
        Shell::Zsh,
        "zsh-multilinea",
        "Zsh: los comandos de varias líneas no aparecen como fragmentos",
    )
    .explain(
        "Zsh guarda los comandos de varias líneas con una barra invertida al final de cada \
         línea. Antes cada línea se leía como una entrada distinta y aparecían fragmentos \
         como `echo $i\\`. Ahora el historial se lee como Zsh lo escribe y los comandos de \
         varias líneas no se sugieren.",
    )
    .summary(
        "Sugiere fragmentos como `echo $i\\`",
        "Solo comandos completos",
    )
    .history("echo hola\nfor i in 1 2 3\\\ndo\\\necho $i\\\ndone\necho adios\n")
    .step(
        Step::keys("Escribe `echo`", "echo")
            .until("la lista", |s| s.shows_list("echo"))
            .expect("solo `echo adios` y `echo hola`", |s| {
                s.has_list("echo", &["echo adios", "echo hola"])
            }),
    )
    .step(
        Step::keys("Retroceso hasta `d`", "\x7f\x7f\x7f\x7fd")
            .until("la línea con `d`", |s| s.prompt_row("d").is_some())
            .expect("no se sugieren `do\\` ni `done`", |s| {
                !s.contains("do\\") && !s.has_line("done")
            }),
    )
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
        "Bash: las sugerencias largas se recortan al ancho de la terminal",
    )
    .explain(
        "Una sugerencia más ancha que la terminal ocupaba varias filas y desplazaba o \
         descuadraba la lista. Ahora cada sugerencia ocupa una sola fila, recortada al \
         ancho de la terminal.",
    )
    .summary(
        "Una sugerencia larga ocupa varias filas",
        "Una fila por sugerencia",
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
            .expect("dos filas, una por sugerencia", |s| {
                s.list("docker").is_some_and(|list| {
                    list.len() == 2
                        && list[0] == "docker ps -a"
                        && list[1].starts_with("docker run --rm")
                })
            }),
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
