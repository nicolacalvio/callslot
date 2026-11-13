use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = callslotBeep)]
    fn callslot_beep(kind: &str);

    #[wasm_bindgen(js_namespace = window, js_name = callslotWake)]
    fn callslot_wake(on: bool);

    #[wasm_bindgen(js_namespace = window, js_name = callslotNotify)]
    fn callslot_notify(title: &str, body: &str);

    #[wasm_bindgen(js_namespace = window, js_name = callslotVibrate)]
    fn callslot_vibrate(ms: u32);

    #[wasm_bindgen(js_namespace = window, js_name = callslotFocus)]
    fn callslot_focus();

    #[wasm_bindgen(js_namespace = window, js_name = callslotDownload)]
    fn callslot_download(name: &str, text: &str);

    #[wasm_bindgen(js_namespace = window, js_name = callslotCopy)]
    fn callslot_copy(text: &str);

    #[wasm_bindgen(js_namespace = window, js_name = callslotCanShareQso)]
    pub fn can_share_qso() -> bool;

    #[wasm_bindgen(js_namespace = window, js_name = callslotExportQso)]
    pub fn export_qso(text: &str, share: bool) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotMic)]
    fn callslot_mic() -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotFetch)]
    fn callslot_fetch(url: &str) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotReadFile)]
    fn callslot_read_file(file: &web_sys::File) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotImportDmrIds)]
    fn callslot_import_dmr_ids(file: &web_sys::File) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirControl)]
    fn callslot_air_control(json: &str);

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirOpen)]
    fn callslot_air_open(json: &str) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirClose)]
    fn callslot_air_close();

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirPtt)]
    fn callslot_air_ptt(down: bool);

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirTune)]
    fn callslot_air_tune(dst: u32, private_call: bool);

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirGain)]
    fn callslot_air_gain(rx_db: i32, tx_db: i32);

    #[wasm_bindgen(js_namespace = window, js_name = callslotAirMute)]
    fn callslot_air_mute(muted: bool);
}

pub fn beep(kind: &str) {
    callslot_beep(kind);
}

pub fn wake(on: bool) {
    callslot_wake(on);
}

pub fn notify(title: &str, body: &str) {
    callslot_notify(title, body);
}

pub fn vibrate(ms: u32) {
    callslot_vibrate(ms);
}

pub fn focus() {
    callslot_focus();
}

pub fn download(name: &str, text: &str) {
    callslot_download(name, text);
}

pub fn copy(text: &str) {
    callslot_copy(text);
}

pub fn hidden() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .map(|d| d.hidden())
        .unwrap_or(false)
}

pub fn prefers_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .map(|list| list.matches())
        .unwrap_or(true)
}

async fn promise_string(promise: js_sys::Promise) -> Result<String, String> {
    let value = JsFuture::from(promise)
        .await
        .map_err(|_| "interrupted".to_string())?;
    if let Some(flag) = value.as_bool() {
        return if flag {
            Ok(String::new())
        } else {
            Err("no".into())
        };
    }
    let text = value.as_string().unwrap_or_default();
    if let Some(rest) = text.strip_prefix("ERR:") {
        Err(rest.to_string())
    } else {
        Ok(text)
    }
}

pub async fn mic_ok() -> bool {
    promise_string(callslot_mic()).await.is_ok()
}

pub async fn fetch_text(url: &str) -> Result<String, String> {
    promise_string(callslot_fetch(url)).await
}

pub async fn read_file(file: &web_sys::File) -> Result<String, String> {
    promise_string(callslot_read_file(file)).await
}

pub async fn import_dmr_ids(file: &web_sys::File) -> Result<usize, String> {
    promise_string(callslot_import_dmr_ids(file))
        .await?
        .parse()
        .map_err(|_| "DMRIDs.dat".into())
}

pub async fn air_open(json: &str) -> Result<(), String> {
    JsFuture::from(callslot_air_open(json))
        .await
        .map(|_| ())
        .map_err(|err| err.as_string().unwrap_or_else(|| "bridge".into()))
}

pub fn air_close() {
    callslot_air_close();
}

pub fn air_ptt(down: bool) {
    callslot_air_ptt(down);
}

pub fn air_tune(dst: u32, private_call: bool) {
    callslot_air_tune(dst, private_call);
}

pub fn air_gain(rx_db: i32, tx_db: i32) {
    callslot_air_gain(rx_db, tx_db);
}

pub fn air_mute(muted: bool) {
    callslot_air_mute(muted);
}

pub fn air_control(value: serde_json::Value) {
    callslot_air_control(&value.to_string());
}
