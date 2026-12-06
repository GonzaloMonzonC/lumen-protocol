use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Opcode {
    Set,
    Kill,
    New,
    If,
    Else,
    For,
    Quit,
    Goto,
    Do,
    Write,
    Read,
    Open,
    Use,
    Close,
    Halt,
    TStart,
    TCommit,
    TRollback,
    Lock,
    Unlock,
    Xecute,
    Expr,
    Label,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Instruction {
    pub opcode: Opcode,
    #[serde(default)]
    pub argument: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub postcondition: Option<String>,
    pub line: usize,
    /// ID único de bucle (solo significativo en `Opcode::For`). Fix 21-sep-2026:
    /// la clave de `loop_frames` era `state.ip-1`, que dentro de un inline
    /// (`D ^RUTINA`) es LA MISMA para todos los FOR anidados (state.ip queda
    /// clavado en la línea D) → colisión de frames → el FOR externo adoptaba el
    /// frame del interno al resumir un yield → replay infinito con devices.
    /// Ahora cada FOR lleva un ID global y `loop_frames` se indexa por él.
    #[serde(default)]
    pub loop_id: u32,
}

/// Contador global de IDs de bucle — único por instrucción FOR en TODO proceso
/// (los programas inline/bodies se compilan ad-hoc; el ID debe ser único entre
/// todos ellos porque comparten el mapa `loop_frames` del VM).
static NEXT_LOOP_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Program {
    pub version: String,
    pub source_hash: String,
    pub instructions: Vec<Instruction>,
    pub labels: BTreeMap<String, usize>,
    pub source: String,
}

#[derive(Debug, Default)]
pub struct Compiler;

impl Compiler {
    pub fn compile(source: &str) -> Result<Program, String> {
        Self::compile_with_opts(source, true, 0)
    }

    pub fn compile_inline(source: &str) -> Result<Program, String> {
        Self::compile_with_opts(source, false, 0)
    }

    /// Compila con un offset de línea base (para bodies inline recompilados en
    /// runtime: los errores reportan su línea REAL en el source original, no 1).
    pub fn compile_with_offset(source: &str, line_offset: usize) -> Result<Program, String> {
        Self::compile_with_opts(source, true, line_offset)
    }

    fn compile_with_opts(source: &str, enable_block_collection: bool, line_offset: usize) -> Result<Program, String> {
        let mut instructions = Vec::new();
        let mut labels = BTreeMap::new();
        // Dividir por líneas RESPETANDO strings abiertos: si una línea termina
        // con una comilla sin cerrar (p. ej. un prompt multi-línea dentro de
        // $DEVICE("llm:call","...")), la siguiente línea es continuación del
        // string y NO debe compilarse como código M.
        // Fix 2026-08-09: prompts largos con comillas rompían el parser
        // (MUNDEF/MFUNCTION) porque source.lines() partía el string.
        // Cada línea lleva su NÚMERO ORIGINAL junto al texto. El fix del `D` a
        // mitad de línea (más abajo) REINYECTA líneas: si el número saliera del
        // índice del vector, cada reinyección desplazaría el número de TODAS las
        // instrucciones siguientes. Medido con el binario anterior: hasta +544
        // líneas de desfase en _pct_DBSYNC.m y 52 rutinas con >10 — los errores
        // en producción apuntarían a la línea equivocada.
        let mut lines: Vec<(String, usize)> = split_lines_respecting_strings(source)
            .into_iter()
            .enumerate()
            .map(|(k, s)| (s, k + 1))
            .collect();
        let mut i = 0;
        while i < lines.len() {
            let raw_line = lines[i].0.as_str();
            let line_number = lines[i].1 + line_offset;
            let trimmed = strip_comment(raw_line).trim();
            let (dot_count, line) = split_dots(trimmed);
            if line.is_empty() { i += 1; continue; }
            let (label, rest) = split_label(line);
            let code = if let Some(label) = label {
                labels.insert(label.to_uppercase(), instructions.len());
                instructions.push(Instruction {
                    opcode: Opcode::Label,
                    argument: label.to_string(),
                    postcondition: None,
                    line: line_number,
                    loop_id: 0,
                });
                rest.trim()
            } else {
                line
            };
            if !code.is_empty() {
                let code_upper = code.trim().to_uppercase();
                let ends_with_do = code_upper.ends_with(" DO") || code_upper.ends_with(" D");
                let has_for = code_upper.contains("FOR")
                    || code_upper.contains(" F ")
                    || code_upper.starts_with("F ");
                let has_if = code_upper.starts_with("IF ")
                    || code_upper.starts_with("I ")
                    || code_upper.contains(" IF ")
                    || code_upper.contains(" I ");
                let for_with_do = ends_with_do && has_for;
                let if_with_do = ends_with_do && has_if && !has_for;

                // La recogida de bloque vive en `collect_dot_body` (función libre):
                // así esta rama puede REINYECTAR líneas en `lines` sin chocar con
                // el préstamo inmutable que imponía la antigua closure.

                // Fix 2026-12-06: `D` desargumentado A MITAD de línea + bloque dot.
                //
                // Formas reales: `I ch=cur D  W "sin cambios"` (%LAPL.m:77),
                // `I sec="c" D  Q` (%LS5.m:13), `F  D  Q:P=""` (%AGENTE.m:157).
                // `ends_with_do` es false porque la línea acaba en OTRA orden, así
                // que la rama de bloque no se activaba y las líneas con punto
                // siguientes se compilaban como sentencias SUELTAS: corrían
                // siempre que se llegara a la línea, ignorando la condición.
                // Medido: con `I x>5 D  Q` y x=1 el bloque se ejecutaba.
                //
                // Se reescribe a la forma que el motor ya trata bien y se
                // REINYECTA en `lines`, para que la recogida de bloque de abajo
                // (for_with_do / if_with_do) haga el trabajo ya probado:
                //     <cabeza> D
                //     . <cola de la misma línea>
                //     <cuerpo con sus dots>
                // Condición ESTRECHA: sólo `D`/`DO` seguido de DOS O MÁS espacios.
                // `D SUBC` (un espacio) es una LLAMADA con argumento y NO se toca:
                // la convención MSM escribe `D  <orden>` con doble espacio justo
                // para distinguirlo. Verificado con T22 (L1–L5) y T23 (N1–N6).
                if enable_block_collection && !ends_with_do {
                    if let Some((head, tail)) = do_desargumentado(code) {
                        let (body_lines, j) = collect_dot_body(&lines, dot_count, i + 1);
                        let pad = ".".repeat(dot_count as usize);
                        let numero = lines[i].1;
                        let mut new_lines: Vec<(String, usize)> = vec![
                            (format!("{}{} D", pad, head.trim()), numero),
                            (format!("{}. {}", pad, tail.trim()), numero),
                        ];
                        for (l, n) in body_lines {
                            if !l.trim().is_empty() {
                                new_lines.push((l, n));
                            }
                        }
                        // [i, j) → las líneas nuevas; el bucle vuelve a entrar en
                        // la MISMA posición, ya sin `D` a mitad. Conservan el
                        // número de línea original para no desfasar diagnósticos.
                        lines.splice(i..j, new_lines);
                        continue;
                    }
                }

                if enable_block_collection && for_with_do {
                    let (body_lines, j) = collect_dot_body(&lines, dot_count, i + 1);
                    let body_trimmed = format!("{}\n{}", code, join_body(&body_lines)).trim().to_string();
                    if !body_trimmed.is_empty() {
                        compile_line(&body_trimmed, line_number, &mut instructions)?;
                    }
                    i = j - 1;
                } else if enable_block_collection && if_with_do {
                    // IF ... DO with optional ELSE DO
                    let (true_body, j) = collect_dot_body(&lines, dot_count, i + 1);
                    let true_body = join_body(&true_body);
                    let mut false_body = String::new();
                    let mut k = j;
                    // Check if next non-empty line at base dots starts with ELSE/E
                    while k < lines.len() {
                        let nl = strip_comment(lines[k].0.as_str()).trim();
                        if nl.is_empty() { k += 1; continue; }
                        let (nd, eline) = split_dots(nl);
                        if nd == dot_count {
                            let eu = eline.trim().to_uppercase();
                            if eu.starts_with("ELSE") || eu.starts_with("E ") || eu == "E" {
                                // Collect ELSE body
                                let (else_body, l) = collect_dot_body(&lines, dot_count, k + 1);
                                let else_body = join_body(&else_body);
                                // Fix 2026-08-28 (ELSE con IF anidado): si el ELSE
                                // es `E I cond D`, el false_body DEBE conservar la
                                // condición (`I cond D\n...`) — antes solo guardaba
                                // el body → la rama se ejecutaba SIEMPRE sin evaluar
                                // su condición (cadena `I a D ... E I b D ... E I c D`
                                // → "b" y "c" se disparaban con a=false).
                                // El eline es "E  I cond D": quitar el prefijo E/ELSE
                                // y comprobar si el resto es un IF.
                                let after_else = eline
                                    .trim()
                                    .trim_start_matches(|c: char| c == 'E' || c.is_whitespace())
                                    .trim_start_matches("LSE")
                                    .trim_start();
                                let after_upper = after_else.to_uppercase();
                                if after_upper.starts_with("I ") || after_upper.starts_with("IF ") {
                                    false_body = format!("{}\n{}", after_else, else_body);
                                } else {
                                    false_body = else_body;
                                }
                                k = l;
                                break;
                            }
                        }
                        break;
                    }
                    // Strip trailing DO/D from IF line since blocks are already collected
                    let condition_text = code.trim_end_matches(" DO").trim_end_matches(" D");
                    // Fix 2026-09-18 (cadena `I c1 I c2 … D` + bloque dot): el resto de
                    // condicionales quedaba DENTRO de la condición (\x01) y eval_expr la
                    // rompía — MUNDEF «undefined variable: …» con operandos simples, o
                    // (comparando strings) evaluaba solo el primer comparando → el bloque
                    // se disparaba SIEMPRE. Normalizar a comas: AND con short-circuit
                    // (misma semántica M que la cadena de IFs).
                    //
                    // Fix 2026-12-06 (comando ANTES del IF que abre el bloque):
                    // `I 'mrok S mrc=$$CLASE^%ERRLLM(resp) I mrc=1!(mrc=2) D` + cuerpo.
                    // La normalización a comas daba por hecho que TODO lo anterior a la
                    // `D` era condición, así que el `S` caía dentro de la condición y
                    // eval_expr reventaba con «undefined variable: mrok S mrc…». Además
                    // mandaba el bloque al primer IF, cuando en M la D pertenece a la
                    // ÚLTIMA condición: el `S` tiene que ejecutarse y decidir el segundo.
                    //
                    // Regla real de M: un `I` gobierna el RESTO de la línea. Si hay
                    // segmentos no condicionales, se reproduce anidando:
                    //     I c1 D
                    //     . resto de la línea … D
                    //     . . cuerpo
                    // y la compilación recursiva del cuerpo inline vuelve a entrar aquí
                    // hasta que sólo queda el IF que abre el bloque.
                    let segments = split_top_segments(condition_text);
                    let pure_chain =
                        !segments.is_empty() && segments.iter().all(|s| is_if_segment(s));
                    if pure_chain {
                        let condition = normalize_if_chain(condition_text);
                        let if_arg = format!(
                            "{}{}{}{}{}",
                            condition, "\x01", true_body.trim(), "\x01", false_body.trim()
                        );
                        compile_line(&if_arg, line_number, &mut instructions)?;
                    } else {
                        // Segmentos con comandos intercalados: anidar (ver emit_if_governs).
                        emit_if_governs(
                            &segments,
                            true_body.trim(),
                            false_body.trim(),
                            line_number,
                            &mut instructions,
                        )?;
                    }
                    i = k - 1;  // Skip ELSE and its body too
                } else {
                    compile_line(code, line_number, &mut instructions)?;
                }
            }
            i += 1;
        }
        // Fix 21-sep-2026: ID único por instrucción FOR (clave de loop_frames).
        for instr in instructions.iter_mut() {
            if matches!(instr.opcode, Opcode::For) {
                instr.loop_id = NEXT_LOOP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let source_hash = format!("{:x}", Sha256::digest(source.as_bytes()));
        Ok(Program {
            version: crate::vm::VM_VERSION.to_string(),
            source_hash,
            instructions,
            labels,
            source: source.to_string(),
        })
    }
}

/// Divide el source en líneas lógicas, pero SI una línea termina con un
/// string M abierto (comilla sin cerrar), continúa acumulando las siguientes
/// líneas dentro del mismo string. Así un prompt multi-línea embebido en
/// $DEVICE("llm:call","...") no se parte en comandos M inválidos.
fn split_lines_respecting_strings(source: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    // Iterar por CHARS (no bytes): `b as char` corrompía el unicode
    // (0xC3 0xA1 = "á" se convertía en "Ã¡" — mojibake en TODO el source
    // con acentos, fix 2026-08-27: $L("áβ")=4 en vez de 2).
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' {
            if quoted {
                // String abierto: el newline es parte del literal
                current.push('\n');
            } else {
                lines.push(std::mem::take(&mut current));
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            if quoted && i + 1 < chars.len() && chars[i + 1] == '"' {
                // Comilla escapada ("") dentro de string — se conserva tal cual
                current.push('"');
                current.push('"');
                i += 2;
                continue;
            }
            quoted = !quoted;
        }
        current.push(ch);
        i += 1;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                i += 2;
                continue;
            }
            quoted = !quoted;
        } else if bytes[i] == b';' && !quoted {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn split_label(line: &str) -> (Option<&str>, &str) {
    // Label ends at first whitespace OR '(' (parameter list), whichever is FIRST
    let ws = line.find(char::is_whitespace).unwrap_or(line.len());
    let paren = line.find('(').unwrap_or(line.len());
    let token_end = ws.min(paren);
    let first = &line[..token_end];
    // Fix 2026-08-28 (etiquetas en minúsculas): antes exigía solo MAYÚSCULAS
    // (`!ch.is_ascii_lowercase() && ch != '_'`) → `D mover(n,lugar)` con etiqueta
    // `mover` daba MLABEL. Los LLM generan etiquetas camelCase/snake_case;
    // MUMPS canónico también las permite. `opcode(first)` ya filtra comandos
    // (case-insensitive), así que un identificador que no es comando es etiqueta.
    if is_identifier(first) && opcode(first).is_none() {
        // If label has parameters (x), consume the (...) block
        let after_label = &line[token_end..].trim_start();
        let after_params = if after_label.starts_with('(') {
            // Find matching close paren
            let mut depth = 0i32;
            let mut close = 0usize;
            for (i, ch) in after_label.char_indices() {
                if ch == '(' { depth += 1; }
                else if ch == ')' { depth -= 1; if depth == 0 { close = i + 1; break; } }
            }
            if close > 0 { &after_label[close..] } else { after_label }
        } else {
            after_label
        };
        (Some(first), after_params)
    } else {
        (None, line)
    }
}

/// ¿Es un identificador M válido? (nombre de etiqueta o variable)
///
/// ⚠ Debe ir en paralelo con `vm::is_identifier`. Hubo una divergencia real:
/// esta versión NO aceptaba `_` y la del VM sí → `SIN_GUION()` se compilaba
/// como EXPR en vez de LABEL, la etiqueta no entraba en el mapa y cualquier
/// `$$SIN_GUION^RUT()` daba "unknown label". Los guiones bajos son legítimos
/// en MUMPS y los LLM los generan constantemente (snake_case).
fn is_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '%')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '%' || ch == '_')
}

/// Split leading dots from a line and return (dot_count, rest_without_dots)
fn split_dots(line: &str) -> (u32, &str) {
    let mut trimmed = line.trim_start();
    let mut count = 0u32;
    loop {
        if trimmed.starts_with('.') {
            count += 1;
            trimmed = trimmed[1..].trim_start();
        } else {
            break;
        }
    }
    (count, trimmed)
}

fn opcode(token: &str) -> Option<Opcode> {
    match token.to_ascii_uppercase().as_str() {
        "S" | "SET" => Some(Opcode::Set),
        "K" | "KILL" => Some(Opcode::Kill),
        "N" | "NEW" => Some(Opcode::New),
        "I" | "IF" => Some(Opcode::If),
        "E" | "ELSE" => Some(Opcode::Else),
        "F" | "FOR" => Some(Opcode::For),
        "Q" | "QUIT" => Some(Opcode::Quit),
        "G" | "GOTO" => Some(Opcode::Goto),
        "D" | "DO" => Some(Opcode::Do),
        "W" | "WRITE" => Some(Opcode::Write),
        "R" | "READ" => Some(Opcode::Read),
        "O" | "OPEN" => Some(Opcode::Open),
        "U" | "USE" => Some(Opcode::Use),
        "C" | "CLOSE" => Some(Opcode::Close),
        "H" | "HALT" => Some(Opcode::Halt),
        "TS" | "TSTART" => Some(Opcode::TStart),
        "TC" | "TCOMMIT" => Some(Opcode::TCommit),
        "TR" | "TROLLBACK" => Some(Opcode::TRollback),
        "L" | "LOCK" => Some(Opcode::Lock),
        "UNLOCK" => Some(Opcode::Unlock),
        "X" | "XECUTE" => Some(Opcode::Xecute),
        _ => None,
    }
}

fn compile_line(
    line: &str,
    line_number: usize,
    instructions: &mut Vec<Instruction>,
) -> Result<(), String> {
    let mut rest = line.trim();
    while !rest.is_empty() {
        // Saltar dots (marcadores de bloque) para compilación recursiva
        rest = rest.trim_start_matches('.').trim_start();
        if rest.is_empty() { break; }
        let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let raw_token = &rest[..token_end];
        let (command_token, postcondition) = raw_token
            .split_once(':')
            .map_or((raw_token, None), |(command, condition)| {
                // Postcondition may include subsequent commands — trim at next boundary
                let boundary = next_command_boundary(condition);
                (command, Some(condition[..boundary].trim().to_string()))
            });
        let Some(command) = opcode(command_token) else {
            instructions.push(Instruction {
                opcode: Opcode::Expr,
                argument: rest.to_string(),
                postcondition: None,
                line: line_number,
                loop_id: 0,
            });
            break;
        };
        if matches!(command, Opcode::For) {
            // Bypass the whole FOR parser until we properly handle it
            // FOR loop body collection is done in a single pass below
        }
        let after_token = rest[token_end..].trim_start();
        if matches!(command, Opcode::For) {
            // (removed debug)
        }
        let consumes_remainder = matches!(command, Opcode::If | Opcode::Else | Opcode::For);
        let has_no_argument = matches!(
            command,
            Opcode::Halt | Opcode::TStart | Opcode::TCommit | Opcode::TRollback
        );
        // For Quit: if next token after postcondition is a command opcode, it has no explicit argument
        // Fix 2026-09-04 (bug Q <var>): variables de 1 letra que colisionan con opcodes
        // (r=R/READ, s=S/SET, q=Q/QUIT, w=W/WRITE...) se interpretaban como comando →
        // `S r=... Q r` compilaba como QUIT sin argumento + READ → función devolvía "".
        // Los comandos M del ecosistema van en MAYÚSCULAS y las variables en minúsculas:
        // solo tratar como no-arg si el token está en mayúsculas (Q W "fin") — un token
        // en minúsculas tras Q es SIEMPRE la variable a devolver (Q r, Q s, Q q).
        let is_quit_no_arg = matches!(command, Opcode::Quit)
            && after_token.trim_start().split_whitespace().next()
                .map_or(false, |tok| {
                    let t = tok.split(':').next().unwrap_or(tok);
                    t == t.to_ascii_uppercase() && opcode(t).is_some()
                });
        let boundary = if has_no_argument || is_quit_no_arg {
            0
        } else if matches!(command, Opcode::For) || consumes_remainder {
            after_token.len()
        } else if matches!(command, Opcode::New) {
            // 04-oct-2026 (BUG del %SS / ss.rut): `N` recibe una LISTA de nombres
            // de variable (`N T L` o `N T,L`). Un nombre de 1 letra colisiona con
            // los opcodes de 1 letra (`L`=LOCK, `S`=SET, `W`=WRITE...). Sin esto,
            // `N T L W "ok"` cortaba en la `L` -> el LOCK se comia el resto ->
            // "global must start with ^". Regla: en la lista de `N`, un token de 1
            // letra es COMANDO solo si va seguido de algo que NO es otro nombre
            // (p.ej. un string/comilla, un ^global, un parentesis, o fin de linea).
            next_new_names_end(after_token)
        } else {
            next_command_boundary(after_token)
        };
        let argument = after_token[..boundary].trim().to_string();
        if matches!(command, Opcode::For) {
            // (removed debug)
        }
        instructions.push(Instruction {
            opcode: command,
            argument,
            postcondition,
            line: line_number,
            loop_id: 0,
        });
        rest = after_token[boundary..].trim_start();
    }
    Ok(())
}

/// 04-oct-2026: fin del argumento de `N`/`NEW` (lista de nombres de variable).
/// Diferencia clave con `next_command_boundary`: en una lista `N T L`, los
/// nombres de 1 letra colisionan con opcodes de 1 letra (`L`=LOCK, `S`=SET,
/// `W`=WRITE, `I`=IF...). Aqui un token de 1 letra se trata como COMANDO solo si
/// el token siguiente NO parece un nombre de variable (es decir, empieza por
/// `"`, `^`, `$`, `(`, dígito, o no existe). Si el siguiente tambien es un
/// identificador simple, seguimos en la lista de nombres. Sin esto, `N T L W "ok"`
/// cortaba en `L` (LOCK) y el resto daba "global must start with ^".
fn next_new_names_end(value: &str) -> usize {
    let mut depth = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                i += 2;
                continue;
            }
            quoted = !quoted;
        } else if !quoted {
            if bytes[i] == b'(' || bytes[i] == b'{' || bytes[i] == b'[' {
                depth += 1;
            } else if bytes[i] == b')' || bytes[i] == b'}' || bytes[i] == b']' {
                depth -= 1;
            } else if bytes[i].is_ascii_whitespace() && depth == 0 {
                let candidate = value[i..].trim_start();
                let end = candidate.find(char::is_whitespace).unwrap_or(candidate.len());
                let token = candidate[..end].split(':').next().unwrap_or_default();
                if token == "." {
                    return i;
                }
                if let Some(_op) = opcode(token) {
                    // ¿El siguiente token parece un nombre de variable de la lista?
                    let after = candidate[end..].trim_start();
                    let nxt = after.split_whitespace().next().unwrap_or("");
                    let nxt_simple_name = !nxt.is_empty()
                        && !nxt.starts_with('"')
                        && !nxt.starts_with('^')
                        && !nxt.starts_with('$')
                        && !nxt.starts_with('(')
                        && !nxt.starts_with('+')
                        && !nxt.starts_with('-')
                        && nxt.chars().next().map_or(false, |c| c.is_ascii_alphanumeric() || c == '%');
                    // token de 1 letra + siguiente nombre simple => es de la lista, NO comando
                    // EXCEPCION: si el siguiente token es una ASIGNACION (`v=...`) o una
                    // llamada, el de 1 letra es un COMANDO (p.ej. `N OP S OP=$G(OP)` ->
                    // S es SET). Sin esto, la lista se comia `S OP=$G(OP)` entera.
                    // Y si NO hay siguiente token (fin de linea), tambien es de la lista
                    // (`N T L` a secas -> L es una variable, no el LOCK).
                    let nxt_is_assignment = nxt.contains('=')
                        || nxt.contains('(')
                        || nxt.starts_with('^');
                    if token.chars().count() == 1 && (nxt_simple_name || nxt.is_empty()) && !nxt_is_assignment {
                        i += 1;
                        continue;
                    }
                    return i;
                }
            }
        }
        i += 1;
    }
    value.len()
}

fn next_command_boundary(value: &str) -> usize {
    let mut depth = 0i32;
    let mut braces = 0i32;
    let mut quoted = false;
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                if quoted && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                quoted = !quoted;
            }
            b'(' if !quoted => depth += 1,
            b')' if !quoted => depth -= 1,
            b'{' if !quoted => braces += 1,
            b'}' if !quoted => braces -= 1,
            byte if byte.is_ascii_whitespace() && !quoted && depth == 0 && braces == 0 => {
                let candidate = value[i..].trim_start();
                // No cortar si el espacio está pegado a un operador binario o
                // separador M ("t + i", "a * b", "W \"x\", var", "s = a _ b"):
                // el token siguiente sería un operando, no un comando
                // ("i" colisiona con IF, "e" con ELSE, "n" con NEW, etc.).
                // Lista COMPLETA de operadores/separadores M (fix 26-08-2026):
                // aritmética (+ - * / \ # **), concat (_), comparación (= < > <= >= '= != [ ]),
                // lógicos (& !), negación ('), separador de argumentos (,).
                if i > 0
                    && matches!(
                        value.as_bytes()[i - 1],
                        b'+' | b'-' | b'*' | b'/' | b'\\' | b'#' | b'=' | b'<' | b'>'
                            | b'_' | b'\'' | b'&' | b',' | b'[' | b']'
                    )
                {
                    i += 1;
                    continue;
                }
                let end = candidate
                    .find(char::is_whitespace)
                    .unwrap_or(candidate.len());
                let token = candidate[..end].split(':').next().unwrap_or_default();
                if token == "." {
                    // Dot block marker — treat as command boundary
                    return i;
                }
                if opcode(token).is_some() {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    value.len()
}

/// Fix 2026-09-18: normaliza una cadena de condicionales M (`I c1 I c2 I c3`)
/// a la forma con comas (`I c1, c2, c3`) — AND con short-circuit, la MISMA
/// semántica que la cadena de IFs. Solo convierte fronteras de comando
/// top-level cuyo token sea I/IF (paréntesis y strings respetados); si dentro
/// de la «condición» aparece otro comando (entrada patológica), el resto se
/// conserva tal cual.
fn normalize_if_chain(condition: &str) -> String {
    let trimmed = condition.trim();
    let upper = trimmed.to_uppercase();
    let head_len = if upper.starts_with("IF ") {
        2
    } else if upper.starts_with("I ") {
        1
    } else {
        return condition.to_string();
    };
    let mut out = String::from(&trimmed[..head_len]);
    let mut rest = trimmed[head_len..].trim_start();
    loop {
        let b = next_command_boundary(rest);
        if b >= rest.len() {
            out.push(' ');
            out.push_str(rest.trim_end());
            break;
        }
        out.push(' ');
        out.push_str(rest[..b].trim_end());
        let after = rest[b..].trim_start();
        let tok_end = after.find(char::is_whitespace).unwrap_or(after.len());
        let token = after[..tok_end].split(':').next().unwrap_or("");
        let tu = token.to_ascii_uppercase();
        if tu == "I" || tu == "IF" {
            out.push(',');
            // El propio `I`/`IF` de la cadena se consume; seguimos con su argumento
            rest = after[tok_end..].trim_start();
        } else {
            out.push(' ');
            out.push_str(after);
            break;
        }
    }
    out
}

/// ¿El segmento empieza por `I`/`IF` (condicional)?
fn is_if_segment(segment: &str) -> bool {
    let t = segment.trim_start();
    let end = t.find(char::is_whitespace).unwrap_or(t.len());
    let token = t[..end].split(':').next().unwrap_or("");
    token.eq_ignore_ascii_case("I") || token.eq_ignore_ascii_case("IF")
}

/// Parte una línea M en segmentos de comando top-level, respetando paréntesis,
/// llaves, strings y los espacios que pertenecen a una expresión (los que van
/// pegados a un operador). `next_command_boundary` ya hace ese trabajo; aquí
/// sólo se acumula. La primera entrada puede ser una condición sin comando
/// (p.ej. `c1,c2` cuando la línea ya venía precedida de su `I`).
/// Recoge las líneas de cuerpo más indentadas que `base_dots`, devolviéndolas
/// con sus dots ORIGINALES (la compilación recursiva los necesita para detectar
/// anidamiento) y el índice de la primera línea NO consumida.
///
/// Antes era una closure dentro de `compile_with_opts`; se sacó a función libre
/// porque la rama del `D` a mitad de línea necesita REINYECTAR líneas en `lines`
/// y el préstamo inmutable de la closure lo impedía.
/// Devuelve el cuerpo con el NÚMERO DE LÍNEA de cada una (no el índice del
/// vector): las líneas reinyectadas por el fix del `D` a mitad llevan el número
/// de la línea original, y el cuerpo tiene que propagarlo.
fn collect_dot_body(
    lines: &[(String, usize)],
    base_dots: u32,
    start: usize,
) -> (Vec<(String, usize)>, usize) {
    let mut body: Vec<(String, usize)> = Vec::new();
    let mut j = start;
    while j < lines.len() {
        let raw = strip_comment(lines[j].0.as_str());
        if raw.trim().is_empty() { j += 1; continue; }
        let (nd, nline) = split_dots(raw);
        // Línea de SOLO comentario (`. ; texto`): tras quitar dots y
        // comentario no queda código → saltarla SIN añadir un DO vacío
        // al body (un DO sin argumento rompe el bloque → MUNDEF).
        if nline.trim().is_empty() { j += 1; continue; }
        if nd > base_dots {
            // Preservar todos los dots originales para que
            // la compilación recursiva (FOR DO anidado)
            // pueda detectar indentación correctamente
            body.push((
                format!("{}{}", ".".repeat(nd as usize), format_args!(" {}", nline.trim())),
                lines[j].1,
            ));
            j += 1;
        } else { break; }
    }
    (body, j)
}

/// Une un cuerpo recogido en el texto multilínea que espera `compile_line`.
/// Los números de línea se ignoran aquí: el cuerpo se compila inline y hereda
/// el de la instrucción que lo gobierna (comportamiento previo).
fn join_body(body: &[(String, usize)]) -> String {
    let mut s = String::new();
    for (l, _) in body {
        s.push_str(l);
        s.push('\n');
    }
    s
}

/// Busca un `D`/`DO` DESARGUMENTADO a mitad de línea y devuelve `(cabeza, cola)`.
///
/// El criterio es el DOBLE ESPACIO: en M `D SUBC` es una llamada (un espacio +
/// entryref) y `D  Q:P=""` es «abre bloque». MSM escribe el desargumentado con
/// dos o más espacios, y eso es lo único que lo distingue sin ambigüedad. Con la
/// condición anterior (cualquier segmento que fuera `D`) también se reescribían
/// llamadas, y aunque las pruebas no mostraron daño, el radio era innecesario.
fn do_desargumentado(code: &str) -> Option<(String, String)> {
    let b = code.as_bytes();
    let mut i = 0usize;
    let mut prof = 0i32;
    let mut en_str = false;
    let mut inicio: Option<usize> = None;
    while i < b.len() {
        let c = b[i] as char;
        if en_str {
            if c == '"' { en_str = false; }
            i += 1;
            continue;
        }
        match c {
            '"' => { en_str = true; inicio = None; }
            '(' | '[' | '{' => { prof += 1; inicio = None; }
            ')' | ']' | '}' => { prof -= 1; inicio = None; }
            ' ' | '\t' => {
                if let Some(ini) = inicio.take() {
                    let tok = &code[ini..i];
                    if tok.eq_ignore_ascii_case("d") || tok.eq_ignore_ascii_case("do") {
                        let mut k = i;
                        while k < b.len() && (b[k] as char == ' ' || b[k] as char == '\t') {
                            k += 1;
                        }
                        if k - i >= 2 && k < b.len() {
                            let head = code[..ini].trim();
                            let tail = code[k..].trim();
                            if !head.is_empty() && !tail.is_empty() {
                                return Some((head.to_string(), tail.to_string()));
                            }
                        }
                    }
                }
            }
            _ => {
                if inicio.is_none() { inicio = Some(i); }
            }
        }
        i += 1;
    }
    None
}

fn split_top_segments(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let b = next_command_boundary(rest);
        if b >= rest.len() {
            out.push(rest.trim().to_string());
            break;
        }
        out.push(rest[..b].trim().to_string());
        rest = rest[b..].trim_start();
    }
    out.retain(|s| !s.is_empty());
    out
}

/// Emite la línea y su bloque dot reproduciendo la regla de M: **un `I`
/// gobierna el resto de la línea**. Los segmentos no condicionales se emiten
/// como instrucciones normales; al llegar a un `I`, todo lo que queda (más el
/// bloque) pasa a ser su cuerpo inline, y la compilación recursiva de ese
/// cuerpo vuelve a aplicar esta misma regla.
///
/// Caso que motivó esto (`%MR.m:29`):
/// `I 'mrok S mrc=$$CLASE^%ERRLLM(resp) I mrc=1!(mrc=2) D` + cuerpo
///   → `I 'mrok` \x01 `S mrc=… I mrc=1!(mrc=2) D` + cuerpo
///   → dentro: `S mrc=…` y luego `I mrc=1!(mrc=2)` \x01 cuerpo
/// El `S` se ejecuta (ya está bajo el guard de `'mrok`) y la última condición
/// decide el bloque — antes el `S` acababa DENTRO de la condición y el bloque
/// colgaba del primer IF.
fn emit_if_governs(
    segments: &[String],
    body: &str,
    false_body: &str,
    line_number: usize,
    instructions: &mut Vec<Instruction>,
) -> Result<(), String> {
    let mut idx = 0;
    while idx < segments.len() {
        let seg = segments[idx].trim();
        if is_if_segment(seg) {
            let after = seg[seg.find(char::is_whitespace).unwrap_or(seg.len())..].trim();
            if after.is_empty() {
                // `I` suelto sin condición: emitir tal cual y seguir
                compile_line(seg, line_number, instructions)?;
                idx += 1;
                continue;
            }
            let rest = segments[idx + 1..].join(" ");
            // Sólo hace falta reañadir la `D` (marcador de bloque) si en el resto
            // queda otro IF que deba adoptar el cuerpo; si no, el bloque entra
            // como líneas siguientes dentro de este mismo guard.
            let rest_has_if = segments[idx + 1..].iter().any(|s| is_if_segment(s));
            let inner = if rest.trim().is_empty() {
                body.trim().to_string()
            } else if body.trim().is_empty() {
                rest.trim().to_string()
            } else if rest_has_if {
                // El resto de la línea MÁS el bloque: al compilarse inline vuelve
                // a entrar en esta misma rama hasta quedarse con un solo IF.
                format!("{} D\n{}", rest.trim(), body.trim())
            } else {
                format!("{}\n{}", rest.trim(), body.trim())
            };
            let if_arg = format!("{}\x01{}\x01{}", seg, inner, false_body.trim());
            compile_line(&if_arg, line_number, instructions)?;
            return Ok(());
        }
        // Comando no condicional: se ejecuta en secuencia (sin guard propio) y
        // se sigue buscando el IF que gobierna el bloque.
        compile_line(seg, line_number, instructions)?;
        idx += 1;
    }
    // Sin ningún IF en la línea: el bloque queda sin guard (no debería ocurrir,
    // porque esta rama exige `has_if`), pero mejor ejecutarlo que perderlo.
    if !body.trim().is_empty() {
        compile_line(body.trim(), line_number, instructions)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_multiple_commands_and_labels() {
        let program = Compiler::compile("S a=1 S b=2\nSUB\nS c=a+b Q").unwrap();
        assert_eq!(program.instructions.len(), 5);
        assert_eq!(program.instructions[0].opcode, Opcode::Set);
        assert_eq!(program.instructions[1].opcode, Opcode::Set);
        assert_eq!(program.labels["SUB"], 2);
    }

    #[test]
    fn comments_respect_strings() {
        let program = Compiler::compile("W \"a;b\" ; real comment").unwrap();
        assert_eq!(program.instructions[0].argument, "\"a;b\"");
    }

    /// Fix 2026-08-28: cadena IF/ELSE con IF anidado — `I a D ... E I b D ...
    /// E I c D`. El compilador perdía la condición de las ramas intermedias
    /// (false_body sin "I cond D") → se ejecutaban siempre (pueblo: escasez
    /// y rumor se disparaban con evento="").
    #[test]
    fn else_if_chain_keeps_conditions() {
        let cases: Vec<(&str, &str)> = vec![
            ("S ev=\"\"\nI ev=\"fiesta\" D\n. S ^E=\"fi\"\nE  I ev=\"escasez\" D\n. S ^E=\"es\"\nE  I ev=\"rumor\" D\n. S ^E=\"ru\"\nW $G(^E) Q", ""),
            ("S ev=\"escasez\"\nI ev=\"fiesta\" D\n. S ^E=\"fi\"\nE  I ev=\"escasez\" D\n. S ^E=\"es\"\nE  I ev=\"rumor\" D\n. S ^E=\"ru\"\nW $G(^E) Q", "es"),
            ("S ev=\"rumor\"\nI ev=\"fiesta\" D\n. S ^E=\"fi\"\nE  I ev=\"escasez\" D\n. S ^E=\"es\"\nE  I ev=\"rumor\" D\n. S ^E=\"ru\"\nW $G(^E) Q", "ru"),
            ("S ev=\"fiesta\"\nI ev=\"fiesta\" D\n. S ^E=\"fi\"\nE  I ev=\"escasez\" D\n. S ^E=\"es\"\nE  I ev=\"rumor\" D\n. S ^E=\"ru\"\nW $G(^E) Q", "fi"),
            // ELSE final simple después de cadena (E D)
            ("S ev=\"x\"\nI ev=\"fiesta\" D\n. S ^E=\"fi\"\nE  I ev=\"escasez\" D\n. S ^E=\"es\"\nE  D\n. S ^E=\"otro\"\nW $G(^E) Q", "otro"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(!matches!(execution, crate::Execution::Error), "{code:?} got {execution:?}");
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-12-06 (`%MR.m:29`): comandos ANTES del IF que abre el bloque.
    /// `I 'mrok S mrc=… I mrc=1!(mrc=2) D` + cuerpo. Antes el `S` caía dentro
    /// de la condición (MUNDEF «undefined variable: mrok S mrc…») y el bloque
    /// colgaba del primer IF → el 404 del LLM se volvía invisible en vez de
    /// decidir la rama de error.
    #[test]
    fn if_line_with_command_before_do_block() {
        // (código, salida esperada)
        let cases: Vec<(&str, &str)> = vec![
            // 'mrok cierto (mrok=0) y mrc=2 → el bloque SÍ corre
            (
                "S mrok=0\nI 'mrok S mrc=2 I mrc=1!(mrc=2) D\n. S ^R=\"ok\"\nW $G(^R) Q",
                "ok",
            ),
            // ya estaba ok (mrok=1): no se ejecuta nada — ni el S ni el bloque,
            // y sin MUNDEF por evaluar mrc sin definir
            (
                "S mrok=1\nI 'mrok S mrc=2 I mrc=1!(mrc=2) D\n. S ^R=\"ok\"\nW $G(^R) Q",
                "",
            ),
            // el S corre (mrc=3) pero la ÚLTIMA condición es falsa → bloque NO.
            // Este es el caso que distingue «arreglado» de «enmascarado».
            (
                "S mrok=0\nI 'mrok S mrc=3 I mrc=1!(mrc=2) D\n. S ^R=\"ok\"\nW $G(^R) Q",
                "",
            ),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} got {execution:?}"
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-12-06: tres comandos con dos condicionales intercalados —
    /// cada `I` gobierna el resto de la línea, así que un fallo en el primero
    /// impide llegar al segundo.
    #[test]
    fn interleaved_guards_nest_in_order() {
        let cases: Vec<(&str, &str)> = vec![
            // b=0 → corta antes del bloque
            (
                "S a=1,b=0\nI a S x=1 I b S y=2 I y=2 D\n. S ^R=\"no\"\nW $G(^R) Q",
                "",
            ),
            // b=1 → el bloque corre
            (
                "S a=1,b=1\nI a S x=1 I b S y=2 I y=2 D\n. S ^R=\"no\"\nW $G(^R) Q",
                "no",
            ),
            // a=0 → no corre ni el primer S ni el bloque
            (
                "S a=0,b=1\nI a S x=1 I b S y=2 I y=2 D\n. S ^R=\"no\"\nW $G(^R) Q",
                "",
            ),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} got {execution:?}"
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-12-06: `I cond S x=1 D` + bloque (el `S` es el último comando antes
    /// de la `D`, sin otro IF detrás). El bloque pertenece al guard: corre con cond
    /// cierta y no con cond falsa.
    #[test]
    fn block_after_trailing_command_stays_guarded() {
        let cases: Vec<(&str, &str)> = vec![
            ("S a=1\nI a S y=1 D\n. S ^R=\"yes\"\nW $G(^R) Q", "yes"),
            ("S a=0\nI a S y=1 D\n. S ^R=\"yes\"\nW $G(^R) Q", ""),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(
                !matches!(execution, crate::Execution::Error),
                "{code:?} got {execution:?}"
            );
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-08-28: operadores lógicos ! y & entre comparaciones
    /// (`a=""!b=""` = OR). Antes find_comparison dividía mal → MUNDEF.
    #[test]
    fn logical_or_and() {
        let cases: Vec<(&str, &str)> = vec![
            ("S a=\"\" S b=\"\" W a=\"\"!b=\"\" Q", "1"),
            ("S a=\"x\" S b=\"\" W a=\"\"!b=\"\" Q", "1"),
            ("S a=\"x\" S b=\"y\" W a=\"\"!b=\"\" Q", "0"),
            ("S a=\"x\" S b=\"y\" W a'=\"\"&b'=\"\" Q", "1"),
            ("S a=\"\" S b=\"y\" W a'=\"\"&b'=\"\" Q", "0"),
            ("S a=3 I a>1&a<5 W \"and\" Q", "and"),
            ("S a=3 I a>5!a<4 W \"or\" Q", "or"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(!matches!(execution, crate::Execution::Error), "{code:?} got {execution:?}");
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-08-28: operador potencia `**` (MUMPS). Los LLM lo generan
    /// (p.ej. dist=(dx*dx+dy*dy)**0.5). Antes: MOPERATOR unknown.
    #[test]
    fn power_operator() {
        let cases: Vec<(&str, &str)> = vec![
            ("W 2**3 Q", "8"),
            ("W 2**0.5 Q", "1.4142135623730951"),
            ("S a=3 W a**2 Q", "9"),
            ("W (5*5+5*5)**0.5 Q", "7.0710678118654755"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(!matches!(execution, crate::Execution::Error), "{code:?} got {execution:?}");
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }

    /// Fix 2026-08-28: etiquetas en minúsculas/camelCase (mover, calcTotal).
    /// Antes split_label exigía solo MAYÚSCULAS → `D mover(x)` daba MLABEL.
    #[test]
    fn labels_lowercase_and_camelcase() {
        let program = Compiler::compile("D mover(1)\nQ\nmover(a)\nS ^R=1\nQ").unwrap();
        assert!(program.labels.contains_key("MOVER"), "labels={:?}", program.labels);
        let program2 = Compiler::compile("D calcTotal(1)\nQ\ncalcTotal(n)\nS ^T=2\nQ").unwrap();
        assert!(program2.labels.contains_key("CALCTOTAL"), "labels={:?}", program2.labels);
    }

    /// Fix 2026-09-18: cadena `I c1 I c2 … D` ante bloque dot — antes la
    /// segunda condición quedaba dentro del argumento \x01: MUNDEF con
    /// operandos simples («undefined variable: 1 I 1=0») y, comparando
    /// strings, el bloque se disparaba SIEMPRE. Ahora: AND con short-circuit.
    #[test]
    fn chained_if_before_do_block() {
        let cases: Vec<(&str, &str)> = vec![
            // números: 1=1 I 1=0 → falso (antes: MUNDEF abortaba el programa)
            ("I 1=1 I 1=0 D\n. W \"no\"\nW \"fin1\" Q", "fin1"),
            ("I 1=1 I 1=1 D\n. W \"si\"\nW \"fin2\" Q", "sifin2"),
            // short-circuit real con variables
            ("S a=1,b=0\nI a=1 I b=1 D\n. W \"no\"\nW \"fin3\" Q", "fin3"),
            ("S a=1,b=1\nI a=1 I b=1 D\n. W \"si \"\nW \"fin4\" Q", "si fin4"),
            ("S a=0,b=1\nI a=1 I b=1 D\n. W \"no\"\nW \"fin5\" Q", "fin5"),
            // globals en la condición (el caso %ARB: id'="" I $G(^X)="")
            ("S id=\"k1\"\nK ^TQ S ^TQ(id)=\"V\"\nI id'=\"\" I $G(^TQ(id))=\"\" D\n. W \"no\"\nW \"fin6\" Q", "fin6"),
            ("S id=\"k1\"\nK ^TQ\nI id'=\"\" I $G(^TQ(id))=\"\" D\n. W \"si \"\nW \"fin7\" Q", "si fin7"),
            // else: corre salvo que TODAS cumplan
            ("S a=0\nI a=1 I a=1 D\n. W \"no\"\nE  D\n. W \"else \"\nW \"fin8\" Q", "else fin8"),
            ("S a=1\nI a=1 I a=1 D\n. W \"si\"\nE  D\n. W \"else\"\nW \"fin9\" Q", "sifin9"),
            ("S a=1\nI a=1 I a=0 D\n. W \"no\"\nE  D\n. W \"else\"\nW \"fin10\" Q", "elsefin10"),
            // cadena también en el ELSE (E I c1 I c2 D)
            ("S a=0,b=1\nI a=1 D\n. W \"no\"\nE  I b=1 I b=1 D\n. W \"else-si \"\nW \"fin11\" Q", "else-si fin11"),
            ("S a=0,b=1\nI a=1 D\n. W \"no\"\nE  I b=1 I b=0 D\n. W \"no2\"\nW \"fin12\" Q", "fin12"),
        ];
        for (code, want) in cases {
            let program = crate::compiler::Compiler::compile(code).unwrap();
            let mut host = crate::MemoryHost::default();
            let mut vm = crate::Vm::new(program, &mut host);
            let execution = vm.run();
            assert!(!matches!(execution, crate::Execution::Error), "{code:?} got {execution:?}");
            assert_eq!(vm.state.output, want, "salida para {code:?}");
        }
    }
}
