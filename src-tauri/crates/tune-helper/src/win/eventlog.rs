//! Lecture native strictement fail-closed du Journal des événements Windows via `wevtapi.dll`.
//!
//! Correctifs GPT & Claude :
//! - Filtre fournisseur + EventID directement dans la requête XPath.
//! - Toute troncature (plafond atteint) ou erreur de parsing XML remonte en `Err(...)` (vrai fail-closed !).
//! - Filtrage strict TDR GPU (`I7`) : ne retient que `LiveKernelEvent` avec `P1 ∈ {141, 117}` et
//!   extrait spécifiquement le champ `ReportId` (jamais un UUID arbitraire ni un dump NDIS `15e`).

use crate::win::wide;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tune_core::diag::StabilityAudit;
use tune_core::time::format_utc;
use tune_core::watchdog::{is_gpu_tdr_code, is_valid_uuid, EventLogSource, WinEvent};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS};
use windows_sys::Win32::System::EventLog::{
    EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender,
    EvtRenderEventXml, EVT_HANDLE,
};

pub const WATCHDOG_DUMPS_DIR: &str = r"C:\Windows\LiveKernelReports\WATCHDOG";

pub struct WinEventLog;

impl WinEventLog {
    fn query_channel_xml(channel: &str, xpath: &str, max_events: usize, fail_on_truncation: bool) -> Result<Vec<String>, String> {
        let ch = wide(channel);
        let xp = wide(xpath);
        let h_query: EVT_HANDLE = unsafe {
            EvtQuery(
                0,
                ch.as_ptr(),
                xp.as_ptr(),
                EvtQueryChannelPath | EvtQueryReverseDirection,
            )
        };
        if h_query == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("EvtQuery({channel}) échec Win32 {err}"));
        }

        let mut results = Vec::new();
        let mut batch = [0isize; 64];
        loop {
            let mut returned = 0u32;
            let ok = unsafe { EvtNext(h_query, batch.len() as u32, batch.as_mut_ptr(), 5000, 0, &mut returned) };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_NO_MORE_ITEMS {
                    break;
                }
                unsafe { EvtClose(h_query) };
                return Err(format!("EvtNext({channel}) échec Win32 {err}"));
            }
            for &h_evt in &batch[..returned as usize] {
                let xml = render_event_xml(h_evt);
                unsafe { EvtClose(h_evt) };
                match xml {
                    Ok(s) => results.push(s),
                    Err(e) => {
                        unsafe { EvtClose(h_query) };
                        return Err(e);
                    }
                }
            }
            if results.len() >= max_events {
                unsafe { EvtClose(h_query) };
                if fail_on_truncation {
                    return Err(format!("journal {channel} tronqué au plafond de {max_events} événements (fail-closed)"));
                }
                return Ok(results);
            }
        }
        unsafe { EvtClose(h_query) };
        Ok(results)
    }
}

fn render_event_xml(h_evt: EVT_HANDLE) -> Result<String, String> {
    let mut used = 0u32;
    let mut prop_count = 0u32;
    unsafe {
        EvtRender(0, h_evt, EvtRenderEventXml, 0, std::ptr::null_mut(), &mut used, &mut prop_count);
    }
    let err = unsafe { GetLastError() };
    if err != ERROR_INSUFFICIENT_BUFFER && used == 0 {
        return Err(format!("EvtRender taille échec Win32 {err}"));
    }
    let mut buf = vec![0u16; (used as usize / 2) + 2];
    let ok = unsafe {
        EvtRender(
            0,
            h_evt,
            EvtRenderEventXml,
            (buf.len() * 2) as u32,
            buf.as_mut_ptr() as *mut _,
            &mut used,
            &mut prop_count,
        )
    };
    if ok == 0 {
        return Err(format!("EvtRender échec Win32 {}", unsafe { GetLastError() }));
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(String::from_utf16_lossy(&buf[..end]))
}

fn xml_attr<'a>(xml: &'a str, tag: &str, attr: &str) -> Option<&'a str> {
    let tag_start = xml.find(tag)?;
    let rest = &xml[tag_start..];
    let tag_end = rest.find('>')?;
    let head = &rest[..tag_end];
    for q in ['\'', '"'] {
        let pat = format!("{attr}={q}");
        if let Some(p) = head.find(&pat) {
            let v = &head[p + pat.len()..];
            if let Some(e) = v.find(q) {
                return Some(&v[..e]);
            }
        }
    }
    None
}

fn xml_tag_text<'a>(xml: &'a str, open_tag: &str, close_tag: &str) -> Option<&'a str> {
    let a = xml.find(open_tag)?;
    let rest = &xml[a + open_tag.len()..];
    let gt = rest.find('>')?;
    let content = &rest[gt + 1..];
    let b = content.find(close_tag)?;
    Some(&content[..b])
}

fn parse_system_event_xml(xml: &str) -> Result<WinEvent, String> {
    let provider = xml_attr(xml, "<Provider", "Name")
        .ok_or("XML événement sans attribut Provider Name")?
        .to_string();
    let event_id: u32 = xml_tag_text(xml, "<EventID", "</EventID>")
        .ok_or("XML événement sans EventID")?
        .trim()
        .parse()
        .map_err(|_| "EventID non numérique".to_string())?;
    let time_str = xml_attr(xml, "<TimeCreated", "SystemTime")
        .ok_or("XML événement sans SystemTime")?;
    let time_utc = tune_core::time::parse_utc(time_str)
        .ok_or_else(|| format!("SystemTime illisible : {time_str}"))?;
    let bugcheck_code = xml
        .find("Name='BugcheckCode'")
        .or_else(|| xml.find("Name=\"BugcheckCode\""))
        .and_then(|pos| {
            let tail = &xml[pos..];
            let gt = tail.find('>')?;
            let end = tail[gt + 1..].find('<')?;
            tail[gt + 1..gt + 1 + end].trim().parse::<u32>().ok()
        });
    Ok(WinEvent {
        event_id,
        provider,
        time_utc,
        message: xml.to_string(),
        bugcheck_code,
    })
}

/// Extrait `(p1_code, report_uuid)` d'un événement XML WER `Application/1001` `LiveKernelEvent` (correctif I7).
/// Retourne :
/// - `Ok(None)` si l'événement n'est pas un `LiveKernelEvent`.
/// - `Ok(Some((p1, uuid)))` si c'est un `LiveKernelEvent` exploitable.
/// - `Err(...)` si l'événement est un `LiveKernelEvent` mais que `P1` ou `ReportId` est illisible (fail-closed !).
pub fn extract_wer_live_kernel_p1_and_uuid(xml: &str) -> Result<Option<(String, String)>, String> {
    if !xml.contains("LiveKernelEvent") {
        return Ok(None);
    }
    let mut datas: Vec<(Option<&str>, &str)> = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<Data") {
        let after = &rest[pos..];
        let Some(gt) = after.find('>') else { break };
        let head = &after[..gt];
        let attr_name = xml_attr(head, "<Data", "Name");
        let content = &after[gt + 1..];
        let Some(end) = content.find("</Data>") else { break };
        datas.push((attr_name, content[..end].trim()));
        rest = &content[end + 7..];
    }

    // Priorité aux champs nommés si le schéma XML les expose (`Name='P1'`, `Name='ReportId'`),
    // sinon schéma positionnel officiel WER 1001 (`EventName="LiveKernelEvent"`, +3 = P1).
    let named_p1 = datas
        .iter()
        .find(|(n, _)| n.map(|s| s.eq_ignore_ascii_case("P1")).unwrap_or(false))
        .map(|(_, v)| *v);
    let positional_p1 = datas
        .iter()
        .position(|(_, d)| *d == "LiveKernelEvent")
        .and_then(|ev_idx| datas.get(ev_idx + 3))
        .map(|(_, v)| *v);

    let p1 = named_p1
        .or(positional_p1)
        .filter(|s| !s.is_empty() && s.len() <= 16)
        .ok_or_else(|| "événement WER LiveKernelEvent sans champ P1 exploitable (fail-closed)".to_string())?
        .to_string();

    let named_uuid_raw = datas
        .iter()
        .find(|(n, _)| {
            n.map(|s| s.eq_ignore_ascii_case("ReportId") || s.eq_ignore_ascii_case("ReportIdentifier"))
                .unwrap_or(false)
        })
        .map(|(_, v)| *v);

    // Correctif I7 : si un champ nommé ReportId existe mais n'est pas un UUID valide, échoue en fail-closed
    // sans jamais substituer un autre UUID arbitraire du document !
    let uuid = match named_uuid_raw {
        Some(v) if is_valid_uuid(v) => v.to_ascii_lowercase(),
        Some(bad) => {
            return Err(format!(
                "événement WER LiveKernelEvent (P1={p1}) avec ReportId nommé invalide '{bad}' (fail-closed)"
            ));
        }
        None => datas
            .iter()
            .rev()
            .map(|(_, d)| *d)
            .find(|d| is_valid_uuid(d))
            .map(|s| s.to_ascii_lowercase())
            .ok_or_else(|| format!("événement WER LiveKernelEvent (P1={p1}) sans ReportId UUID valide (fail-closed)"))?,
    };

    Ok(Some((p1, uuid)))
}

impl EventLogSource for WinEventLog {
    fn query_system_events(&self, since_utc: i64, event_ids: &[u32]) -> Result<Vec<WinEvent>, String> {
        if event_ids.is_empty() {
            return Ok(Vec::new());
        }
        // Filtre strict (fournisseurs pertinents + EventIDs) directement dans XPath pour éviter tout bruit/troncature
        let ids_expr = event_ids
            .iter()
            .map(|id| format!("EventID={id}"))
            .collect::<Vec<_>>()
            .join(" or ");
        let providers_expr = [
            "User32",
            "EventLog",
            "Microsoft-Windows-Kernel-General",
            "Microsoft-Windows-Kernel-Power",
            "Microsoft-Windows-WER-SystemErrorReporting",
            "Microsoft-Windows-WHEA-Logger",
            "Display",
        ]
        .iter()
        .map(|p| format!("@Name='{p}'"))
        .collect::<Vec<_>>()
        .join(" or ");
        let since_iso = format_utc(since_utc);
        let xpath = format!(
            "*[System[Provider[{providers_expr}] and ({ids_expr}) and TimeCreated[@SystemTime>='{since_iso}']]]"
        );
        let xmls = Self::query_channel_xml("System", &xpath, 5000, true)?;
        let mut out = Vec::with_capacity(xmls.len());
        for x in &xmls {
            out.push(parse_system_event_xml(x)?);
        }
        Ok(out)
    }

    fn query_wer_gpu_tdr_report_ids(&self) -> Result<Vec<String>, String> {
        // Fenêtre glissante 365 j pour éviter la troncature permanente au-delà de 25 000 événements historiques
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let since_365d = format_utc(now.saturating_sub(365 * 86_400));
        let xpath = format!(
            "*[System[Provider[@Name='Windows Error Reporting'] and EventID=1001 and TimeCreated[@SystemTime>='{since_365d}']]]"
        );
        let xmls = Self::query_channel_xml("Application", &xpath, 25_000, true)?;
        let mut ids = BTreeSet::new();
        for xml in &xmls {
            if let Some((p1, uuid)) = extract_wer_live_kernel_p1_and_uuid(xml)? {
                if is_gpu_tdr_code(&p1) {
                    ids.insert(uuid);
                }
            }
        }
        Ok(ids.into_iter().collect())
    }

    fn list_watchdog_dumps_since(&self, since_utc: i64) -> Result<Vec<String>, String> {
        let dir = Path::new(WATCHDOG_DUMPS_DIR);
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let rd = std::fs::read_dir(dir).map_err(|e| format!("lecture {WATCHDOG_DUMPS_DIR} : {e}"))?;
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let meta = match entry.metadata() {
                Ok(m) if m.is_file() => m,
                _ => continue,
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            if modified > since_utc {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        out.sort();
        Ok(out)
    }
}

pub fn audit_stability_90d() -> StabilityAudit {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let since_90d = now - 90 * 86_400;
    let log = WinEventLog;

    let sys = log.query_system_events(since_90d, &[41, 18, 19, 4101]);
    let wer_tdr = log.query_wer_gpu_tdr_report_ids();
    let dumps = log.list_watchdog_dumps_since(0).unwrap_or_default();

    match (sys, wer_tdr) {
        (Ok(evts), Ok(tdr_ids)) => {
            let kp41 = evts.iter().filter(|e| e.event_id == 41 && e.provider == "Microsoft-Windows-Kernel-Power").count() as u32;
            let whea = evts.iter().filter(|e| matches!(e.event_id, 18 | 19) && e.provider == "Microsoft-Windows-WHEA-Logger").count() as u32;
            let d4101 = evts.iter().filter(|e| e.event_id == 4101 && e.provider.eq_ignore_ascii_case("Display")).count() as u32;
            StabilityAudit {
                eventlog_ok: true,
                eventlog_error: None,
                kp41_count_90d: kp41,
                whea_count_90d: whea,
                display_4101_count_90d: d4101,
                unique_wer_live_kernel_count: tdr_ids.len() as u32,
                watchdog_dumps_count: dumps.len() as u32,
            }
        }
        (Err(e), _) | (_, Err(e)) => StabilityAudit {
            eventlog_ok: false,
            eventlog_error: Some(e),
            watchdog_dumps_count: dumps.len() as u32,
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wer_1001_p1_141_vs_15e_ndis() {
        let wer_141 = r#"<Event><EventData><Data>LKD_0x141</Data><Data>0</Data><Data>LiveKernelEvent</Data><Data>Non disponible</Data><Data>0</Data><Data>141</Data><Data>ffff</Data><Data>a1b2c3d4-e5f6-7890-abcd-ef1234567890</Data></EventData></Event>"#;
        let (p1, uuid) = extract_wer_live_kernel_p1_and_uuid(wer_141).unwrap().unwrap();
        assert_eq!(p1, "141");
        assert!(is_gpu_tdr_code(&p1));
        assert_eq!(uuid, "a1b2c3d4-e5f6-7890-abcd-ef1234567890");

        let wer_15e = r#"<Event><EventData><Data>LKD_0x15e</Data><Data>0</Data><Data>LiveKernelEvent</Data><Data>Non disponible</Data><Data>0</Data><Data>15e</Data><Data>ffff</Data><Data>11111111-2222-3333-4444-555555555555</Data></EventData></Event>"#;
        let (p1_ndis, _) = extract_wer_live_kernel_p1_and_uuid(wer_15e).unwrap().unwrap();
        assert_eq!(p1_ndis, "15e");
        assert!(!is_gpu_tdr_code(&p1_ndis));

        let malformed = r#"<Event><EventData><Data>LiveKernelEvent</Data></EventData></Event>"#;
        assert!(extract_wer_live_kernel_p1_and_uuid(malformed).is_err());
    }

    #[test]
    fn system_xml_parser_fails_closed_on_malformed_xml() {
        assert!(parse_system_event_xml("<Event><System></System></Event>").is_err());
    }
}
