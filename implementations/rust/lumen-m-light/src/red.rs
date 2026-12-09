//! Utilidades de red que **sobreviven** al descubrimiento v1.
//!
//! El descubrimiento v1 de `lumen-m-light::lan` (broadcast `255.255.255.255:47113`,
//! texto `LUMEN1|id=…`, sin identidad) se **eliminó** con ADR-004: hay un solo
//! protocolo, el anuncio v2 firmado de `lumen-flota`. Anunciar y descubrir ya no
//! viven aquí.
//!
//! Lo único que se conserva es `ip_local()`, que no tiene nada que ver con el
//! descubrimiento: la usa `host.rs` para `$DEVICE("net","ip")` y para elegir la
//! interfaz del grupo multicast. Se queda en su propio módulo para que el
//! borrado sea literal: no queda un `lan.rs` de 319 líneas del que sólo se usa
//! una función.

use std::net::UdpSocket;

/// IP local de salida (la que usa el sistema para ir hacia fuera).
///
/// No se lee de `/proc` ni de la configuración: se abre un socket UDP y se
/// pregunta al sistema a qué dirección quedaría enlazado. Funciona igual en
/// Windows y en Linux, no genera tráfico (UDP connect no envía nada) y no
/// necesita permisos. Si no hay ruta, devuelve vacío — nunca una IP inventada.
pub fn ip_local() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La función nunca inventa: o devuelve una IP parseable, o vacío.
    #[test]
    fn ip_local_es_vacia_o_una_ip() {
        let ip = ip_local();
        assert!(ip.is_empty() || ip.parse::<std::net::IpAddr>().is_ok());
    }

    /// No devuelve loopback: se pregunta por la ruta de salida.
    #[test]
    fn ip_local_no_es_loopback() {
        let ip = ip_local();
        assert!(ip.is_empty() || !ip.starts_with("127."));
    }
}
