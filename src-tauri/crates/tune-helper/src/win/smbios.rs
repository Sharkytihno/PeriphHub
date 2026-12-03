//! Lecture native de la table SMBIOS Type 17 (barrettes RAM : taille, DDR4/DDR5, fréquence nominale & configurée)
//! via `GetSystemFirmwareTable('RSMB', ...)` — aucun droit admin ni PowerShell/WMI requis !

use tune_core::diag::RamModuleInfo;
use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

const RSMB_SIGNATURE: u32 = u32::from_be_bytes(*b"RSMB");

pub fn read_ram_modules() -> Result<Vec<RamModuleInfo>, String> {
    let needed = unsafe { GetSystemFirmwareTable(RSMB_SIGNATURE, 0, std::ptr::null_mut(), 0) };
    if needed == 0 {
        return Err(format!("GetSystemFirmwareTable(RSMB) échec : {}", std::io::Error::last_os_error()));
    }
    let mut buf = vec![0u8; needed as usize];
    let got = unsafe { GetSystemFirmwareTable(RSMB_SIGNATURE, 0, buf.as_mut_ptr(), needed) };
    if got < 8 {
        return Err("Table SMBIOS RSMB trop courte".into());
    }
    let table_len = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
    let end = (8 + table_len).min(got as usize);
    Ok(parse_smbios_type17(&buf[8..end]))
}

pub fn parse_smbios_type17(raw: &[u8]) -> Vec<RamModuleInfo> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 4 <= raw.len() {
        let typ = raw[i];
        let len = raw[i + 1] as usize;
        if len < 4 || i + len > raw.len() {
            break;
        }
        let body = &raw[i..i + len];

        // Collecte les chaînes terminées par \0 qui suivent la structure (fin = double \0)
        let mut s_pos = i + len;
        let mut strings: Vec<String> = Vec::new();
        while s_pos < raw.len() {
            if raw[s_pos] == 0 {
                s_pos += 1;
                if strings.is_empty() && s_pos < raw.len() && raw[s_pos] == 0 {
                    s_pos += 1;
                }
                break;
            }
            let start = s_pos;
            while s_pos < raw.len() && raw[s_pos] != 0 {
                s_pos += 1;
            }
            strings.push(String::from_utf8_lossy(&raw[start..s_pos]).trim().to_string());
            if s_pos < raw.len() {
                s_pos += 1; // saute le \0
            }
            if s_pos < raw.len() && raw[s_pos] == 0 {
                s_pos += 1; // fin des chaînes
                break;
            }
        }

        if typ == 17 && len >= 0x1B {
            let get_str = |idx_offset: usize| -> String {
                if idx_offset < body.len() {
                    let idx = body[idx_offset] as usize;
                    if idx >= 1 && idx <= strings.len() {
                        return strings[idx - 1].clone();
                    }
                }
                String::new()
            };
            let u16_at = |off: usize| -> u16 {
                if off + 2 <= body.len() {
                    u16::from_le_bytes([body[off], body[off + 1]])
                } else {
                    0
                }
            };
            let u32_at = |off: usize| -> u32 {
                if off + 4 <= body.len() {
                    u32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
                } else {
                    0
                }
            };

            let raw_size = u16_at(0x0C);
            let size_mb: u64 = if raw_size == 0 || raw_size == 0xFFFF {
                0
            } else if raw_size == 0x7FFF {
                (u32_at(0x1C) & 0x7FFF_FFFF) as u64
            } else if (raw_size & 0x8000) != 0 {
                ((raw_size & 0x7FFF) as u64) / 1024
            } else {
                raw_size as u64
            };

            let mem_type = match body.get(0x12).copied().unwrap_or(0) {
                0x18 => "DDR3",
                0x1A => "DDR4",
                0x1E => "LPDDR4",
                0x22 => "DDR5",
                0x23 => "LPDDR5",
                _ => "Inconnu",
            };

            let mut max_speed = u16_at(0x15) as u32;
            if max_speed == 0xFFFF && len >= 0x58 {
                max_speed = u32_at(0x54);
            }
            let mut cfg_speed = if len >= 0x22 { u16_at(0x20) as u32 } else { 0 };
            if cfg_speed == 0xFFFF && len >= 0x5C {
                cfg_speed = u32_at(0x58);
            }
            if cfg_speed == 0 {
                cfg_speed = max_speed;
            }

            let locator = get_str(0x10);
            let manufacturer = get_str(0x17);
            let part_number = get_str(0x1A);

            if size_mb > 0 {
                out.push(RamModuleInfo {
                    locator,
                    manufacturer,
                    part_number,
                    size_mb,
                    max_speed_mts: max_speed,
                    configured_speed_mts: cfg_speed,
                    memory_type: mem_type.into(),
                });
            }
        }

        if typ == 127 {
            break;
        }
        i = s_pos;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_ddr5_type17_table() {
        let mut t = vec![0u8; 0x22];
        t[0] = 17; // Type 17
        t[1] = 0x22; // Length
        t[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes()); // 16 GiB
        t[0x10] = 1; // Locator string #1
        t[0x12] = 0x22; // DDR5
        t[0x15..0x17].copy_from_slice(&6000u16.to_le_bytes()); // Rated 6000
        t[0x17] = 2; // Manufacturer #2
        t[0x1A] = 3; // PartNumber #3
        t[0x20..0x22].copy_from_slice(&4800u16.to_le_bytes()); // Configured 4800 (JEDEC!)
        t.extend_from_slice(b"DIMM_A2\0Kingston\0KF560C30-16\0\0");
        let mods = parse_smbios_type17(&t);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].size_mb, 16384);
        assert_eq!(mods[0].memory_type, "DDR5");
        assert_eq!(mods[0].max_speed_mts, 6000);
        assert_eq!(mods[0].configured_speed_mts, 4800);
        assert_eq!(mods[0].locator, "DIMM_A2");
        assert_eq!(mods[0].part_number, "KF560C30-16");
    }
}
