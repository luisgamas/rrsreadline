//! Renders the captured screens as a self-contained HTML page, a Markdown
//! summary and a plain-text dump.

use crate::engine::{Capture, Status};
use crate::model::{Cell, Color, Scenario, Screen};
use std::fmt::Write as _;

/// The binaries being compared, as shown in the report.
pub struct Labels {
    pub before: String,
    pub after: String,
}

pub enum Verdict {
    /// The "after" binary passes every check and the "before" one does not.
    Improved,
    /// The feature is new and the "after" binary passes every check.
    New,
    /// Both binaries pass every check.
    NoDifference,
    /// The "after" binary fails a check.
    AfterFails,
    /// The scenario could not run here.
    Skipped(String),
}

impl Verdict {
    pub fn emoji(&self) -> &'static str {
        match self {
            Verdict::Improved | Verdict::New => "✅",
            Verdict::NoDifference => "⚠️",
            Verdict::AfterFails => "❌",
            Verdict::Skipped(_) => "⏭️",
        }
    }

    pub fn text(&self) -> String {
        match self {
            Verdict::Improved => "Mejora verificada".to_owned(),
            Verdict::New => "Nuevo, verificado".to_owned(),
            Verdict::NoDifference => "Sin diferencia visible".to_owned(),
            Verdict::AfterFails => "El después no cumple".to_owned(),
            Verdict::Skipped(reason) => format!("Omitido: {reason}"),
        }
    }

    pub fn is_success(&self) -> bool {
        matches!(self, Verdict::Improved | Verdict::New)
    }
}

pub struct Outcome<'a> {
    pub scenario: &'a Scenario,
    pub before: Vec<Capture>,
    pub after: Vec<Capture>,
    pub verdict: Verdict,
}

/// Decides whether a scenario demonstrates its improvement.
pub fn verdict(scenario: &Scenario, before: &[Capture], after: &[Capture]) -> Verdict {
    if let Some(Status::Failed(reason)) = after
        .iter()
        .map(|capture| &capture.status)
        .find(|status| matches!(status, Status::Failed(_)))
    {
        return Verdict::Skipped(reason.clone());
    }
    let checked: Vec<usize> = scenario
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.expect.is_some())
        .map(|(index, _)| index)
        .collect();
    let after_ok = checked
        .iter()
        .all(|&index| after[index].expect_met == Some(true));
    if !after_ok {
        return Verdict::AfterFails;
    }
    if scenario.after_only {
        return Verdict::New;
    }
    let before_differs = checked
        .iter()
        .any(|&index| before[index].expect_met != Some(true));
    if before_differs {
        Verdict::Improved
    } else {
        Verdict::NoDifference
    }
}

/// Describes the keys a step sends, one token per key or typed text.
pub fn describe_keys(bytes: &[u8]) -> Vec<String> {
    const NAMED: &[(&[u8], &str)] = &[
        (b"\x1b[A", "↑"),
        (b"\x1b[B", "↓"),
        (b"\x1bOA", "↑ (modo aplicación)"),
        (b"\x1bOB", "↓ (modo aplicación)"),
        (b"\x1b[12~", "F2"),
        (b"\x1b[Z", "Shift-Tab"),
        (b"\x1b", "Esc"),
        (b"\r", "Enter"),
        (b"\t", "Tab"),
        (b"\x7f", "Retroceso"),
        (b"\x03", "Ctrl-C"),
        (b"\x07", "Ctrl-G"),
        (b"\x15", "Ctrl-U"),
        (b"\x04", "Ctrl-D"),
    ];
    let mut tokens = Vec::new();
    let mut text = Vec::new();
    let mut rest = bytes;
    'outer: while !rest.is_empty() {
        for (sequence, name) in NAMED {
            if rest.starts_with(sequence) {
                if !text.is_empty() {
                    tokens.push(String::from_utf8_lossy(&text).into_owned());
                    text.clear();
                }
                tokens.push((*name).to_owned());
                rest = &rest[sequence.len()..];
                continue 'outer;
            }
        }
        text.push(rest[0]);
        rest = &rest[1..];
    }
    if !text.is_empty() {
        tokens.push(String::from_utf8_lossy(&text).into_owned());
    }
    tokens
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

/// Escapes text and turns `code` spans into `<code>`.
fn inline(text: &str) -> String {
    let mut html = String::new();
    for (index, part) in text.split('`').enumerate() {
        if index % 2 == 1 {
            let _ = write!(html, "<code>{}</code>", escape(part));
        } else {
            html.push_str(&escape(part));
        }
    }
    html
}

const DEFAULT_FG: &str = "#d4d4d4";
const DEFAULT_BG: &str = "#1b1e24";

fn css_color(color: Color, foreground: bool) -> String {
    const BASIC: [&str; 16] = [
        "#1b1e24", "#e06c75", "#98c379", "#e5c07b", "#61afef", "#c678dd", "#56b6c2", "#d4d4d4",
        "#5c6370", "#ff7b86", "#b5e890", "#ffd88a", "#7cc4ff", "#de98f0", "#7fd4df", "#ffffff",
    ];
    match color {
        Color::Default => (if foreground { DEFAULT_FG } else { DEFAULT_BG }).to_owned(),
        Color::Idx(index) if index < 16 => BASIC[usize::from(index)].to_owned(),
        Color::Idx(index) if index < 232 => {
            let levels = [0u8, 95, 135, 175, 215, 255];
            let index = index - 16;
            format!(
                "#{:02x}{:02x}{:02x}",
                levels[usize::from(index / 36)],
                levels[usize::from(index / 6 % 6)],
                levels[usize::from(index % 6)]
            )
        }
        Color::Idx(index) => {
            let level = 8 + 10 * (index - 232);
            format!("#{level:02x}{level:02x}{level:02x}")
        }
        Color::Rgb(red, green, blue) => format!("#{red:02x}{green:02x}{blue:02x}"),
    }
}

fn cell_style(cell: &Cell) -> String {
    let (mut fg, mut bg) = (cell.fg, cell.bg);
    let mut style = String::new();
    if cell.inverse {
        std::mem::swap(&mut fg, &mut bg);
        // Swapping the defaults themselves: light background, dark text.
        let fg_css = if fg == Color::Default {
            DEFAULT_BG.to_owned()
        } else {
            css_color(fg, true)
        };
        let bg_css = if bg == Color::Default {
            DEFAULT_FG.to_owned()
        } else {
            css_color(bg, false)
        };
        let _ = write!(style, "color:{fg_css};background:{bg_css};");
    } else {
        if fg != Color::Default {
            let _ = write!(style, "color:{};", css_color(fg, true));
        }
        if bg != Color::Default {
            let _ = write!(style, "background:{};", css_color(bg, false));
        }
    }
    if cell.bold {
        style.push_str("font-weight:bold;");
    }
    if cell.dim {
        style.push_str("opacity:.6;");
    }
    if cell.italic {
        style.push_str("font-style:italic;");
    }
    if cell.underline {
        style.push_str("text-decoration:underline;");
    }
    style
}

/// Number of rows needed to show the content and the cursor of `screen`.
fn used_rows(screen: &Screen) -> usize {
    let content = screen.last_row().map_or(0, |row| row + 1);
    let cursor = screen.cursor.map_or(0, |(row, _)| usize::from(row) + 1);
    content.max(cursor)
}

/// Renders the first `rows` rows of a screen as `<pre>` content with styled
/// spans and the cursor.
fn render_screen(screen: &Screen, rows: usize) -> String {
    let mut html = String::new();
    for (row_index, row) in screen.cells.iter().enumerate().take(rows) {
        let cursor_col = screen
            .cursor
            .filter(|(row, _)| usize::from(*row) == row_index)
            .map(|(_, col)| usize::from(col));
        // Drop trailing blank, unstyled cells (but keep the cursor cell).
        let mut end = row.len();
        while end > 0 {
            let cell = &row[end - 1];
            let blank = (cell.text.is_empty() || cell.text == " ")
                && cell.bg == Color::Default
                && !cell.inverse;
            if blank && cursor_col.is_none_or(|col| col < end - 1) {
                end -= 1;
            } else {
                break;
            }
        }
        let mut run_style: Option<String> = None;
        let mut run_text = String::new();
        let flush = |html: &mut String, style: &Option<String>, text: &mut String| {
            if text.is_empty() {
                return;
            }
            match style.as_deref() {
                Some("") | None => html.push_str(&escape(text)),
                Some(style) => {
                    let _ = write!(html, "<span style=\"{style}\">{}</span>", escape(text));
                }
            }
            text.clear();
        };
        for (col, cell) in row.iter().enumerate().take(end) {
            if cell.continuation {
                continue;
            }
            let text = if cell.text.is_empty() {
                " "
            } else {
                cell.text.as_str()
            };
            if Some(col) == cursor_col {
                flush(&mut html, &run_style, &mut run_text);
                let _ = write!(html, "<span class=\"cur\">{}</span>", escape(text));
                run_style = None;
                continue;
            }
            let style = cell_style(cell);
            if run_style.as_deref() != Some(style.as_str()) {
                flush(&mut html, &run_style, &mut run_text);
                run_style = Some(style);
            }
            run_text.push_str(text);
        }
        flush(&mut html, &run_style, &mut run_text);
        if cursor_col.is_some_and(|col| col >= end) {
            html.push_str("<span class=\"cur\"> </span>");
        }
        html.push('\n');
    }
    html
}

fn badge(class: &str, text: &str) -> String {
    format!("<span class=\"badge {class}\">{}</span>", inline(text))
}

fn render_panel(
    capture: &Capture,
    side: &str,
    label: &str,
    expect: Option<&str>,
    before: bool,
    rows: usize,
) -> String {
    let mut badges = String::new();
    match &capture.status {
        Status::Ok => {}
        Status::NoResponse => badges.push_str(&badge("info", "sin respuesta")),
        Status::TimedOut(what) => {
            badges.push_str(&badge("info", &format!("no llegó a «{what}»")));
        }
        Status::Failed(reason) => badges.push_str(&badge("bad", &format!("error: {reason}"))),
        Status::Unavailable => {}
    }
    if let (Some(description), Some(met)) = (expect, capture.expect_met) {
        let (class, text) = match (before, met) {
            (false, true) => ("ok", format!("✔ {description}")),
            (false, false) => ("bad", format!("✘ no cumple: {description}")),
            (true, false) => ("bad", format!("✘ no se cumple: {description}")),
            (true, true) => ("same", "= también cumple".to_owned()),
        };
        badges.push_str(&badge(class, &text));
    }
    let body = match (&capture.status, &capture.screen) {
        (Status::Unavailable, _) => format!(
            "<div class=\"term na\">No disponible en {}</div>",
            escape(label)
        ),
        (_, Some(screen)) => format!("<pre class=\"term\">{}</pre>", render_screen(screen, rows)),
        (_, None) => "<div class=\"term na\">Sin captura</div>".to_owned(),
    };
    format!(
        "<figure class=\"panel {side}\"><figcaption><span class=\"side\">{} · {}</span>{badges}</figcaption>{body}</figure>",
        if before { "Antes" } else { "Después" },
        escape(label),
    )
}

/// Shows a history fixture; invalid UTF-8 bytes are shown as `\xNN`.
fn show_bytes(bytes: &[u8]) -> String {
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

const CSS: &str = r#"
:root { color-scheme: light; --ok:#1a7f37; --bad:#c0392b; --muted:#6a737d; }
* { box-sizing: border-box; }
body { margin: 0; font: 15px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; color: #1f2328; background: #f6f8fa; }
main { max-width: 1400px; margin: 0 auto; padding: 24px 28px 64px; }
h1 { margin: 0 0 4px; font-size: 28px; }
h2 { margin: 0 0 8px; font-size: 21px; display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
h3 { margin: 18px 0 6px; font-size: 15px; }
.meta { color: var(--muted); margin: 0 0 18px; }
code { font: 13px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; background: #eaeef2; padding: 1px 5px; border-radius: 4px; }
table.summary { width: 100%; border-collapse: collapse; background: #fff; border: 1px solid #d0d7de; border-radius: 8px; overflow: hidden; margin-bottom: 28px; }
.summary th, .summary td { padding: 8px 12px; border-bottom: 1px solid #d8dee4; text-align: left; vertical-align: top; }
.summary th { background: #eef1f4; font-weight: 600; }
.summary td.state { white-space: nowrap; }
.summary tr.group th { background: #ddf4ff; color: #0550ae; font-size: 14px; }
.summary tr.group th span { font-weight: normal; color: var(--muted); margin-left: 8px; font-size: 13px; }
aside.try { background: #fff; border: 1px solid #d0d7de; border-left: 4px solid #0969da; border-radius: 8px; padding: 12px 18px; margin: 0 0 24px; }
aside.try h2 { font-size: 17px; margin: 0 0 6px; }
aside.try p { margin: 0 0 8px; }
aside.try dl { margin: 0; display: grid; grid-template-columns: max-content 1fr; gap: 4px 16px; }
aside.try dt { margin: 0; }
aside.try dd { margin: 0; color: #57606a; }
.summary a { color: #0969da; text-decoration: none; }
section.scenario { background: #fff; border: 1px solid #d0d7de; border-radius: 10px; padding: 18px 20px; margin: 0 0 24px; }
.shell { font-size: 12px; font-weight: 600; padding: 2px 8px; border-radius: 10px; background: #ddf4ff; color: #0550ae; }
.verdict { font-size: 13px; font-weight: 600; color: var(--muted); }
h2 .top { margin-left: auto; font-size: 12px; font-weight: normal; color: #0969da; text-decoration: none; }
p.explain { margin: 4px 0 10px; max-width: 980px; }
details { margin: 6px 0 4px; color: var(--muted); }
details pre { color: #1f2328; background: #f6f8fa; padding: 8px 10px; border-radius: 6px; overflow-x: auto; font-size: 12.5px; }
.keys { margin: 0 0 8px; color: var(--muted); font-size: 13px; }
kbd { font: 12px ui-monospace, SFMono-Regular, Menlo, monospace; background: #fff; border: 1px solid #c4cbd3; border-bottom-width: 2px; border-radius: 5px; padding: 1px 6px; margin-right: 4px; color: #1f2328; white-space: pre; }
.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(520px, 1fr)); gap: 14px; }
figure.panel { margin: 0; min-width: 0; }
figcaption { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; margin-bottom: 6px; font-size: 13px; }
.side { font-weight: 600; margin-right: 4px; }
.panel.before .side { color: #8250df; }
.panel.after .side { color: #0969da; }
.badge { font-size: 12px; padding: 1px 8px; border-radius: 10px; border: 1px solid transparent; }
.badge.ok { background: #dafbe1; color: var(--ok); border-color: #aceebb; }
.badge.bad { background: #ffebe9; color: var(--bad); border-color: #ffcecb; }
.badge.same { background: #fff8c5; color: #7d4e00; border-color: #f2df8a; }
.badge.info { background: #eaeef2; color: #57606a; }
.term { margin: 0; padding: 10px 12px; background: #1b1e24; color: #d4d4d4; border-radius: 8px; font: 12.5px/1.35 ui-monospace, SFMono-Regular, Menlo, Consolas, "DejaVu Sans Mono", monospace; overflow-x: auto; box-shadow: inset 0 0 0 1px #2c313a; }
.term .cur { background: #e5c07b; color: #1b1e24; }
.term.na { color: #8b949e; font-style: italic; display: flex; align-items: center; justify-content: center; min-height: 120px; }
footer { color: var(--muted); font-size: 13px; margin-top: 32px; }
"#;

/// The outcomes grouped by [`crate::model::Shell::group`], in order of first
/// appearance.
fn groups<'o, 'a>(outcomes: &'o [Outcome<'a>]) -> Vec<(&'static str, Vec<&'o Outcome<'a>>)> {
    let mut groups: Vec<(&'static str, Vec<&Outcome<'_>>)> = Vec::new();
    for outcome in outcomes {
        let group = outcome.scenario.shell.group();
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, members)) => members.push(outcome),
            None => groups.push((group, vec![outcome])),
        }
    }
    groups
}

/// The "try it yourself" box: the commands of `scripts/try.sh`.
const TRY_IT: &str = "<aside class=\"try\"><h2>Cómo probarlo tú mismo</h2>\
<p>Desde una copia del repositorio, <code>scripts/try.sh</code> abre una shell aislada \
(<code>HOME</code> temporal, sin tocar tus archivos de inicio, tu historial real ni el binario \
instalado) que se borra al salir:</p><dl>\
<dt><code>scripts/try.sh</code></dt><dd>Compila esta copia y la prueba en tu shell con una copia de tu historial.</dd>\
<dt><code>scripts/try.sh --version v0.1.6</code></dt><dd>La misma prueba con la versión anterior (descargada y verificada con SHA-256), para comparar.</dd>\
<dt><code>scripts/try.sh --shell bash</code> · <code>scripts/try.sh --shell fish</code></dt><dd>Elige la shell (Bash 4.4+ y fish 4.0+; por defecto, tu shell de inicio).</dd>\
<dt><code>scripts/try.sh --history demo</code></dt><dd>Usa un historial de demostración: comandos largos, acentos, CJK y un bucle de varias líneas.</dd>\
<dt><code>scripts/try.sh --install</code> · <code>scripts/try.sh --restore</code></dt><dd>Sustituye <code>~/.local/bin/rrsreadline</code> por esta versión (guardando una copia) y la restaura.</dd>\
<dt><code>scripts/showcase.sh --open</code></dt><dd>Vuelve a generar este informe.</dd>\
</dl></aside>";

pub fn html(outcomes: &[Outcome<'_>], labels: &Labels, generated: &str) -> String {
    let mut html = String::new();
    let _ = write!(
        html,
        "<!doctype html>\n<html lang=\"es\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>rrsreadline: antes y después</title><style>{CSS}</style></head><body><main>\
         <h1>rrsreadline: antes y después</h1>\
         <p class=\"meta\">Antes: <code>{}</code> · Después: <code>{}</code> · Generado el {}</p>\
         <p>Cada escenario arranca una shell real en una pseudo-terminal con un <code>HOME</code> \
         temporal y un historial de prueba, envía las mismas teclas a las dos versiones y captura \
         la pantalla tal como se vería (colores incluidos; el cursor aparece resaltado). La marca \
         ✔/✘ de cada panel indica si esa pantalla cumple la mejora descrita.</p>",
        escape(&labels.before),
        escape(&labels.after),
        escape(generated),
    );
    html.push_str(TRY_IT);
    html.push_str(
        "<table class=\"summary\" id=\"resumen\"><thead><tr><th>Mejora</th><th>Antes</th>\
         <th>Después</th><th>Estado</th></tr></thead>",
    );
    for (group, members) in groups(outcomes) {
        let verified = members
            .iter()
            .filter(|outcome| outcome.verdict.is_success())
            .count();
        let _ = write!(
            html,
            "<tbody><tr class=\"group\"><th colspan=\"4\">{} <span>{verified}/{} verificados</span></th></tr>",
            escape(group),
            members.len(),
        );
        for outcome in members {
            let scenario = outcome.scenario;
            let _ = write!(
                html,
                "<tr><td><a href=\"#{}\">{}</a></td><td>{}</td><td>{}</td><td class=\"state\">{} {}</td></tr>",
                scenario.id,
                inline(scenario.title),
                inline(scenario.before_summary),
                inline(scenario.after_summary),
                outcome.verdict.emoji(),
                escape(&outcome.verdict.text()),
            );
        }
        html.push_str("</tbody>");
    }
    html.push_str("</table>");

    for outcome in outcomes {
        let scenario = outcome.scenario;
        let _ = write!(
            html,
            "<section class=\"scenario\" id=\"{}\"><h2>{} <span class=\"shell\">{}</span>\
             <span class=\"verdict\">{} {}</span><a class=\"top\" href=\"#resumen\">↑ resumen</a></h2>\
             <p class=\"explain\">{}</p>",
            scenario.id,
            inline(scenario.title),
            scenario.shell.label(),
            outcome.verdict.emoji(),
            escape(&outcome.verdict.text()),
            inline(scenario.explanation),
        );
        let mut fixture = format!(
            "<details><summary>Historial de prueba (<code>~/{}</code>)",
            scenario.shell.history_file()
        );
        let mut extra = Vec::new();
        if !scenario.env.is_empty() {
            extra.push(
                scenario
                    .env
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        if !scenario.epilogue.is_empty() {
            extra.push(scenario.epilogue.trim().to_owned());
        }
        if !extra.is_empty() {
            let _ = write!(fixture, " · <code>{}</code>", escape(&extra.join("; ")));
        }
        match scenario.generated_history {
            Some((description, _)) => {
                let _ = write!(fixture, "</summary><p>{}</p>", inline(description));
            }
            None => {
                let _ = write!(
                    fixture,
                    "</summary><pre>{}</pre>",
                    escape(&show_bytes(&scenario.history))
                );
            }
        }
        if !scenario.prelude.is_empty() {
            let _ = write!(
                fixture,
                "<p>Antes de cargar la integración:</p><pre>{}</pre>",
                escape(scenario.prelude.trim())
            );
        }
        if let Some(config) = scenario.config {
            let _ = write!(
                fixture,
                "<p><code>~/.config/rrsreadline/config.toml</code></p><pre>{}</pre>",
                escape(config)
            );
        }
        fixture.push_str("</details>");
        html.push_str(&fixture);

        for (index, step) in scenario.steps.iter().enumerate() {
            let _ = write!(
                html,
                "<h3>Paso {}: {}</h3>",
                index + 1,
                inline(&step.caption)
            );
            let (what, keys) = match &step.action {
                crate::model::Action::Keys(bytes) => (
                    "Teclas",
                    describe_keys(bytes)
                        .iter()
                        .map(|key| format!("<kbd>{}</kbd>", escape(key)))
                        .collect::<String>(),
                ),
                crate::model::Action::Run(args) => (
                    "Comando",
                    format!("<kbd>rrsreadline {}</kbd>", escape(&args.join(" "))),
                ),
                crate::model::Action::Sh(line) => {
                    ("Comando", format!("<kbd>{}</kbd>", escape(line)))
                }
            };
            let _ = write!(
                html,
                "<p class=\"keys\">{what}: {keys}</p><div class=\"pair\">"
            );
            let expect = step.expect.as_ref().map(|check| check.description.as_str());
            // Both panels show the same number of rows: what either needs,
            // and at least a few so short screens still look like a terminal.
            let rows = [&outcome.before[index], &outcome.after[index]]
                .iter()
                .filter_map(|capture| capture.screen.as_ref())
                .map(used_rows)
                .max()
                .unwrap_or(0)
                .max(4);
            html.push_str(&render_panel(
                &outcome.before[index],
                "before",
                &labels.before,
                expect,
                true,
                rows,
            ));
            html.push_str(&render_panel(
                &outcome.after[index],
                "after",
                &labels.after,
                expect,
                false,
                rows,
            ));
            html.push_str("</div>");
        }
        html.push_str("</section>");
    }
    html.push_str(
        "<footer>Generado por <code>scripts/showcase.sh</code> \
         (<code>examples/showcase.rs</code>). Los escenarios se definen en \
         <code>examples/showcase/scenarios.rs</code>.</footer></main></body></html>\n",
    );
    html
}

/// Markdown table cell text: backticks are kept, pipes escaped.
fn md(text: &str) -> String {
    text.replace('|', "\\|")
}

pub fn markdown(outcomes: &[Outcome<'_>], labels: &Labels, generated: &str) -> String {
    let mut text = format!(
        "# rrsreadline: antes y después\n\nAntes: `{}` · Después: `{}` · Generado el {}\n\n\
         Detalle con capturas de pantalla: [index.html](index.html)\n",
        labels.before, labels.after, generated
    );
    for (group, members) in groups(outcomes) {
        let _ = write!(
            text,
            "\n## {group}\n\n| Mejora | Antes | Después | Estado |\n| --- | --- | --- | --- |\n"
        );
        for outcome in members {
            let scenario = outcome.scenario;
            let _ = writeln!(
                text,
                "| [{}](index.html#{}) | {} | {} | {} {} |",
                md(scenario.title),
                scenario.id,
                md(scenario.before_summary),
                md(scenario.after_summary),
                outcome.verdict.emoji(),
                md(&outcome.verdict.text()),
            );
        }
    }
    text
}

/// Every captured screen as plain text, for reviewing scenarios.
pub fn screens(outcomes: &[Outcome<'_>], labels: &Labels) -> String {
    let mut text = String::new();
    for outcome in outcomes {
        let scenario = outcome.scenario;
        let _ = writeln!(
            text,
            "=== {} — {} [{} {}]",
            scenario.id,
            scenario.title,
            outcome.verdict.emoji(),
            outcome.verdict.text()
        );
        for (index, step) in scenario.steps.iter().enumerate() {
            let _ = writeln!(text, "--- paso {}: {}", index + 1, step.caption);
            for (label, capture) in [
                (&labels.before, &outcome.before[index]),
                (&labels.after, &outcome.after[index]),
            ] {
                let _ = writeln!(
                    text,
                    "[{label}] estado: {:?}; cumple: {:?}",
                    capture.status, capture.expect_met
                );
                if let Some(screen) = &capture.screen {
                    let last = screen.last_row().map_or(0, |row| row + 1);
                    for row in &screen.rows[..last] {
                        let _ = writeln!(text, "  │{row}");
                    }
                }
            }
        }
        text.push('\n');
    }
    text
}
