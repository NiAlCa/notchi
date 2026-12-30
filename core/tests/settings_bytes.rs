//! Los bytes de `settings.json` (D600): lo que escribe `to_pretty`, contra
//! los archivos de `tests/settings/ref`.

mod common;

use notchi_core::addon;
use notchi_core::settings::Settings;
use notchi_core::settings_edit::to_pretty;
use notchi_core::store::parse_json;
use serde_json::Value;

fn bytes(s: &Settings) -> Vec<u8> {
    to_pretty(s).unwrap()
}

/// Lee como lo hace la app: `parse_json` y saneado.
fn read(text: &str) -> Settings {
    parse_json::<Settings>(text).unwrap().sanitized()
}

/// Compara con la referencia y exige que releer y reescribir no cambie nada.
fn check(name: &str, s: &Settings) {
    let out = bytes(s);
    // Conserva los archivos anteriores como casos de migración. Comprueba la
    // nueva línea (incluida su posición) y compara el resto byte a byte.
    let enabled = name != "changed.json";
    let line = format!("  \"fullscreen_hud\": {enabled},\n");
    let text = std::str::from_utf8(&out).unwrap();
    let (_, after) = text.split_once("\n  \"hide_fullscreen\": ").unwrap();
    assert!(after.split_once('\n').unwrap().1.starts_with(&line), "{name}");
    common::check(&format!("settings/ref/{name}"), text.replacen(&line, "", 1).as_bytes());
    assert_eq!(bytes(&read(std::str::from_utf8(&out).unwrap())), out, "{name}: releer cambia bytes");
}

#[test]
fn default_settings_bytes() {
    let _alone = addon::scoped(false);
    check("default.json", &Settings::default());
}

#[test]
fn legacy_settings_bytes() {
    let _alone = addon::scoped(false);
    check("legacy.json", &Settings::legacy());
    // Quien actualiza sin ninguna clave escrita queda igual.
    assert_eq!(
        bytes(&read(&format!(r#"{{"settings_version":{}}}"#, Settings::legacy().settings_version))),
        bytes(&Settings::legacy())
    );
}

#[test]
fn a_v25_file_rewritten_bytes() {
    let _alone = addon::scoped(false);
    check("from_v25.json", &read(include_str!("settings/v25.json")));
}

/// Unos ajustes con todo distinto de los de serie (`changed.in.json`): un
/// campo nuevo que no se añada ahí hace fallar la prueba.
#[test]
fn all_changed_settings_bytes() {
    let _alone = addon::scoped(false);
    let input = include_str!("settings/changed.in.json");
    let input = input.replacen('{', "{\"fullscreen_hud\":false,", 1);
    let s = read(&input);
    check("changed.json", &s);
    // Nada de lo escrito en la entrada se ha perdido ni corregido al leerlo.
    let value = |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap();
    let out = value(&bytes(&s));
    assert_eq!(out, value(input.as_bytes()));
    let mut same = Vec::new();
    unchanged("", &value(&bytes(&Settings::default())), &out, &mut same);
    assert_eq!(same, ["settings_version"], "claves que siguen con el valor de serie");
}

/// Las hojas de `now` que valen como en `stock`. Las listas se comparan
/// enteras.
fn unchanged(at: &str, stock: &Value, now: &Value, out: &mut Vec<String>) {
    match now {
        Value::Object(map) => {
            for (k, v) in map {
                let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                unchanged(&path, &stock[k.as_str()], v, out);
            }
        }
        _ if stock == now => out.push(at.to_string()),
        _ => {}
    }
}
