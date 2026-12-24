// Ouverture de la fenêtre, même quand Windows tarde.
//
// WebView2 (le composant d'affichage de Windows) peut mettre trop longtemps à répondre, juste après
// l'ouverture de session par exemple : la création de la fenêtre échoue (0x800705B4, délai dépassé)
// et PeriphHub s'arrêtait sans rien dire. On relance alors un PeriphHub neuf, quelques fois, puis on
// explique le problème.

use std::time::Duration;
use tauri::{AppHandle, WebviewWindowBuilder};

const RETRY_ARG: &str = "--reessai=";
const MAX_RETRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(4);

/// Nombre de relances déjà faites (0 au premier lancement)
fn retries(args: impl Iterator<Item = String>) -> u32 {
    args.filter_map(|a| a.strip_prefix(RETRY_ARG)?.parse().ok()).last().unwrap_or(0)
}

/// Arguments de la relance : les mêmes, avec le compteur à jour ; None quand il faut renoncer
fn next_args(args: &[String]) -> Option<Vec<String>> {
    let n = retries(args.iter().cloned());
    (n < MAX_RETRIES).then(|| {
        let mut v: Vec<String> = args.iter().filter(|a| !a.starts_with(RETRY_ARG)).cloned().collect();
        v.push(format!("{RETRY_ARG}{}", n + 1));
        v
    })
}

/// Au tout début : une relance laisse d'abord le temps à Windows, et à l'exemplaire précédent de se fermer
pub fn wait_if_retry() {
    if retries(std::env::args().skip(1)) > 0 {
        std::thread::sleep(PAUSE);
    }
}

/// Crée la fenêtre principale (tauri.conf.json, « create: false »). Ne revient pas en cas d'échec.
pub fn main_window(app: &AppHandle, hidden: bool) {
    // WebView2 absent : Tauri afficherait son propre message, en anglais seulement, à chaque relance et même
    // au démarrage de Windows. On le vérifie donc avant de créer la fenêtre.
    let missing = tauri::webview_version().is_err();
    let made = if missing {
        Err("WebView2 introuvable".to_string())
    } else {
        app.config().app.windows.iter()
            .try_for_each(|c| WebviewWindowBuilder::from_config(app, c)?.build().map(|_| ()))
            .map_err(|e| e.to_string())
    };
    let Err(e) = made else { return };
    crate::system::note_error(&format!("fenêtre non créée : {e}"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let (Some(next), Ok(exe)) = (next_args(&args), std::env::current_exe()) {
        // Sans le verrou « une seule instance », que Windows libère à la fin de ce processus
        if std::process::Command::new(exe).args(next).spawn().is_ok() {
            std::process::exit(0);
        }
    }
    if !hidden {
        explain(missing);
    }
    std::process::exit(1);
}

const NO_ANSWER: &str = "PeriphHub n’a pas réussi à ouvrir sa fenêtre : WebView2, le composant d’affichage de Windows, ne répond pas.\n\
    Redémarrez le PC, puis rouvrez PeriphHub. Vos réglages sont intacts.\n\n\
    PeriphHub could not open its window: WebView2, the Windows display component, is not responding.\n\
    Restart the PC, then open PeriphHub again. Your settings are safe.";
const NOT_FOUND: &str = "PeriphHub n’a pas réussi à ouvrir sa fenêtre : WebView2, le composant d’affichage de Windows, est introuvable sur ce PC.\n\
    Réinstallez PeriphHub : son installeur le remet en place. Vos réglages sont intacts.\n\n\
    PeriphHub could not open its window: WebView2, the Windows display component, was not found on this PC.\n\
    Install PeriphHub again: its installer puts it back. Your settings are safe.";

fn explain(missing: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK, MB_SETFOREGROUND};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = w(if missing { NOT_FOUND } else { NO_ANSWER });
    let title = w("PeriphHub");
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relance_trois_fois_puis_renonce_en_gardant_les_arguments() {
        let mut args = vec!["--background".to_string()];
        for n in 1..=MAX_RETRIES {
            args = next_args(&args).expect("encore un essai");
            assert_eq!(args, ["--background".to_string(), format!("--reessai={n}")]);
            assert_eq!(retries(args.iter().cloned()), n);
        }
        assert_eq!(next_args(&args), None);
    }

    #[test]
    fn premier_lancement() {
        assert_eq!(retries(["--reessai=abc".to_string()].into_iter()), 0);
        assert_eq!(retries(std::iter::empty()), 0);
    }

    /// WebView2 absent : vérifié avant la création, sinon Tauri bloque sur son propre message à chaque relance
    #[test]
    fn webview2_absent_verifie_avant_la_creation() {
        let src = include_str!("opening.rs");
        assert!(src.find("tauri::webview_version()").unwrap() < src.find("WebviewWindowBuilder::from_config").unwrap());
        assert!(NOT_FOUND.contains("Réinstallez") && NO_ANSWER.contains("Redémarrez"));
    }

    /// La fenêtre ne doit plus être créée par Tauri lui-même : son échec y est fatal
    #[test]
    fn fenetre_creee_par_periphhub() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        for w in conf["app"]["windows"].as_array().unwrap() {
            assert_eq!(w["create"], false, "{}", w["label"]);
        }
    }
}
