//! Volcado del IR compilado de un corpus, para comparar compiladores.
//!
//! Objetivo: probar que un cambio en `compiler.rs` es QUIRÚRGICO. Se compila
//! cada `.m` con el compilador viejo y con el nuevo, se vuelca el flujo de
//! instrucciones y se comparan los dos volcados: las rutinas que no contienen
//! la forma afectada deben dar un IR byte a byte idéntico.
//!
//! A diferencia de `corpus_parse`, este test NO valida sintaxis: `compile` es
//! permisivo y difiere errores a runtime. Lo que compara es la ESTRUCTURA
//! generada, que es donde un cambio de parser puede hacer daño silencioso.
//!
//! Uso:
//!   MVM_CORPUS_DIR=... IR_OUT=/tmp/ir_nuevo.txt cargo test --test ir_dump -- --nocapture
//!
//! Sin las dos variables el test no hace nada.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[test]
fn volcar_ir() {
    let (Some(dir), Some(out_path)) = (
        std::env::var_os("MVM_CORPUS_DIR"),
        std::env::var_os("IR_OUT"),
    ) else {
        println!("SKIP: faltan MVM_CORPUS_DIR y/o IR_OUT");
        return;
    };
    let dir = Path::new(&dir);
    assert!(dir.is_dir(), "MVM_CORPUS_DIR no es un directorio: {dir:?}");

    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("leer corpus")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "m").unwrap_or(false))
        .collect();
    files.sort();

    let mut out = String::new();
    let mut rutinas = 0usize;
    let mut instrs = 0usize;

    for f in &files {
        let nombre = f.file_name().unwrap().to_string_lossy().to_string();
        let src = match fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                writeln!(out, "### {nombre} LECTURA-ERROR {e}").ok();
                continue;
            }
        };
        match lumen_mlight::Compiler::compile(&src) {
            Ok(p) => {
                rutinas += 1;
                writeln!(out, "### {nombre} ok n={}", p.instructions.len()).ok();
                for (idx, ins) in p.instructions.iter().enumerate() {
                    // loop_id se omite a propósito: es un contador global que
                    // depende del orden, no del parser.
                    writeln!(
                        out,
                        "{idx:04} {:?}|{}|{}",
                        ins.opcode,
                        ins.line,
                        ins.argument.replace('\n', "\\n"),
                    )
                    .ok();
                    instrs += 1;
                }
            }
            Err(e) => {
                writeln!(out, "### {nombre} ERROR {e}").ok();
            }
        }
    }

    fs::write(Path::new(&out_path), out).expect("escribir IR_OUT");
    println!(
        "volcadas {rutinas} rutinas / {} ficheros, {instrs} instrucciones -> {:?}",
        files.len(),
        out_path
    );
}
