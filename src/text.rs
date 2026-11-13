use serde::{Deserialize, Serialize};

macro_rules! texts {
    ($($name:ident => $en:expr, $it:expr;)*) => {
        pub struct T { $(pub $name: &'static str,)* }
        const EN: T = T { $($name: $en,)* };
        const IT: T = T { $($name: $it,)* };

        #[cfg(test)]
        fn assert_complete(lang: Lang) {
            let catalog = t(lang);
            $(assert!(!catalog.$name.trim().is_empty(), "{lang:?}: {}", stringify!($name));)*
        }
    };
}

texts! {
    advanced => "Advanced settings", "Impostazioni avanzate";
    show_more => "Show more", "Mostra altri";
    recommended => "Recommended", "Consigliato";
    choose_endpoint => "Choose a valid destination from Radio.", "Scegli una destinazione valida dalla schermata Radio.";
    reflector_module => "Module", "Modulo";
    scan => "Scan favourites", "Scansiona preferiti";
    stop_scan => "Stop scan", "Ferma scansione";
    scan_need => "Add a favourite talkgroup first.", "Aggiungi un talkgroup ai preferiti.";
    scan_live => "Scan starts on an idle Homebrew connection.", "La scansione parte su una connessione Homebrew libera.";
    car_mode => "Car Mode", "Modalità auto";
    car_dim => "Dim", "Attenua";
    car_exit => "Exit Car Mode", "Esci dalla modalità auto";
    car_load => "Open Car Mode on page load.", "Apri la modalità auto al caricamento della pagina.";
    aprs_locator => "Maidenhead locator", "Locatore Maidenhead";
    aprs_pass => "APRS-IS passcode", "Passcode APRS-IS";
    aprs_map => "Station location", "Posizione della stazione";
    qso_share => "Share on QSO map", "Condividi sulla mappa QSO";
    qso_share_help => "While connected, show your callsign, radio mode, transmit status and approximate grid square to other CallSlot users.", "Quando sei connesso, mostra agli altri utenti di CallSlot il nominativo, il modo radio, lo stato TX e il quadrante approssimativo.";
    aprs_map_open => "Open in OpenStreetMap", "Apri in OpenStreetMap";
    aprs_locator_invalid => "Enter a valid Maidenhead locator.", "Inserisci un locatore Maidenhead valido.";
    aprs_messages => "APRS messages", "Messaggi APRS";
    aprs_to => "Destination callsign", "Nominativo di destinazione";
    aprs_message => "Message", "Messaggio";
    aprs_send => "Send", "Invia";
    aprs_need => "Enter a destination and message.", "Inserisci destinatario e messaggio.";
    aprs_offline => "APRS-IS is offline.", "APRS-IS è disconnesso.";
    aprs_sent => "Message sent to APRS-IS.", "Messaggio inviato ad APRS-IS.";
    burst_fail => "The bridge declined the control burst.", "Il bridge ha rifiutato il burst di controllo.";
    favourite_server => "Favourite server", "Master preferito";
    app => "CallSlot by IU3NNX", "CallSlot by IU3NNX";
    unknown_caller => "Unknown caller", "Chiamante sconosciuto";
    droidstar_ids_help => "Download the DroidStar directory and import it to resolve DMR IDs on this device.", "Scarica la rubrica di DroidStar e importala per associare i nominativi agli ID DMR su questo dispositivo.";
    import_droidstar_ids => "Import DMRIDs.dat", "Importa DMRIDs.dat";
    local_line => "Press connect to open the master in this profile.", "Premi connetti per aprire il master di questo profilo.";
    live_line => "Linked. Voice is AMBE+2 from mbelib-neo and goes only to the master in this profile.", "Collegato. La voce è AMBE+2 di mbelib-neo e va solo al master di questo profilo.";
    linking => "Linking to the master…", "Collegamento al master…";
    need_host => "Edit the profile and select a master.", "Modifica il profilo e seleziona un master.";
    air_bridge => "The Callslot bridge did not answer.", "Il bridge di Callslot non ha risposto.";
    air_master => "Master address rejected. Edit your profile and select a master from the list.", "Indirizzo del master rifiutato. Modifica il profilo e scegli un master dall’elenco.";
    air_busy => "The bridge is already serving the maximum number of sessions.", "Il bridge ha già il numero massimo di sessioni.";
    air_timeout => "The master did not answer.", "Il master non ha risposto.";
    air_rejected => "The master rejected the session.", "Il master ha rifiutato la sessione.";
    air_rejected_id => "The master rejected the connection before authentication (RPTL). Check DMR ID and ESSID.", "Il master ha rifiutato la connessione prima dell’autenticazione (RPTL). Controlla ID DMR ed ESSID.";
    air_rejected_auth => "The master refused authentication (RPTK). Check the Hotspot Security password for this DMR ID in SelfCare.", "Il master ha rifiutato l’autenticazione (RPTK). Verifica la password Hotspot Security di questo ID DMR in SelfCare.";
    air_rejected_config => "Authentication passed. The master rejected the station configuration (RPTC).", "Autenticazione riuscita. Il master ha rifiutato la configurazione della stazione (RPTC).";
    air_invalid_challenge => "The master sent an invalid authentication challenge.", "Il master ha inviato una richiesta di autenticazione non valida.";
    air_vocoder => "The mbelib-neo vocoder did not load. Rebuild the bridge.", "Il vocoder mbelib-neo non si è caricato. Ricompila il bridge.";
    air_closed => "The bridge closed the session.", "Il bridge ha chiuso la sessione.";
    air_network => "The bridge could not open the master address.", "Il bridge non ha potuto aprire l'indirizzo del master.";
    radio => "Radio", "Radio";
    profiles => "Profiles", "Profili";
    settings => "Settings", "Impostazioni";
    receiving => "Receiving", "Ricezione";
    last_heard => "Last heard", "Ultimo ascolto";
    transmitting => "Transmitting", "Trasmissione";
    idle => "Idle", "In attesa";
    not_connected => "Not connected", "Non connesso";
    exercise => "Exercise", "Esercizio";
    hold_to_talk => "Hold to talk", "Tieni premuto per parlare";
    tap_to_talk => "Tap to talk", "Tocca per parlare";
    release_to_stop => "Release to stop", "Rilascia per chiudere";
    tap_to_stop => "Tap to stop", "Tocca per chiudere";
    channel_busy => "Channel busy — incoming call", "Canale occupato — chiamata in arrivo";
    connect_first => "Connect a profile", "Connetti un profilo";
    activity => "Activity log", "Registro attività";
    clear => "Clear", "Svuota";
    columns => "Columns", "Colonne";
    done => "Done", "Fatto";
    group_call => "Group call", "Chiamata di gruppo";
    private_call => "Private call", "Chiamata privata";
    time_h => "Time", "Ora";
    callsign_h => "Callsign", "Nominativo";
    target_h => "Target", "Destinazione";
    dur_h => "Dur", "Dur";
    add_profile => "Add profile", "Aggiungi profilo";
    connect => "Connect", "Connetti";
    disconnect => "Disconnect", "Disconnetti";
    active => "Active", "Attivo";
    edit_profile => "Edit profile", "Modifica profilo";
    save => "Save", "Salva";
    profile_name => "Profile name", "Nome profilo";
    callsign => "Callsign", "Nominativo";
    dmr_id => "DMR ID", "ID DMR";
    essid => "ESSID", "ESSID";
    essid_help => "Use ESSID 01–99 when the same DMR ID is on more than one desk.", "Usa un ESSID 01–99 se lo stesso ID DMR è su più di una postazione.";
    server => "Server", "Server";
    address => "Address", "Indirizzo";
    password => "Password", "Password";
    password_note => "The local profile supplies the password to the bridge for authentication.", "Il profilo locale passa la password al bridge per l’autenticazione.";
    talkgroup => "Talkgroup", "Talkgroup";
    select_tg => "Select a talkgroup", "Scegli un talkgroup";
    empty_profiles => "No profiles yet.", "Nessun profilo.";
    empty_log => "The log is empty.", "Il registro è vuoto.";
    create_prompt => "Create a profile, then connect.", "Crea un profilo e connettilo.";
    audio => "Audio", "Audio";
    radio_set => "Radio", "Radio";
    network => "Network", "Rete";
    aprs => "APRS", "APRS";
    notifications => "Notifications", "Notifiche";
    system => "System", "Sistema";
    dmr_data => "DMR data", "Dati DMR";
    firmware => "Firmware", "Firmware";
    about => "About", "Informazioni";
    agc => "AGC", "AGC";
    agc_rx => "RX gain", "Guadagno RX";
    agc_tx => "TX gain", "Guadagno TX";
    agc_help => "AGC holds the level steady. Turn it off to use the slider.", "L'AGC tiene il livello fermo. Spegnilo per usare il cursore.";
    manual_range => "Manual level, −24 dB to +24 dB. Used only while AGC is off.", "Livello manuale, da −24 dB a +24 dB. Vale solo con l'AGC spento.";
    key_tone => "Key tone", "Tono tasti";
    key_tone_help => "A short beep on buttons and cards.", "Un beep breve su pulsanti e schede.";
    ptt_tone => "PTT tone", "Tono PTT";
    ptt_tone_help => "Two beeps when a transmission starts.", "Due beep all'inizio della trasmissione.";
    end_tone => "End tone", "Tono di chiusura";
    end_tone_help => "A beep when you release PTT.", "Un beep quando rilasci il PTT.";
    sound => "Sound feedback", "Riscontri sonori";
    ptt_mode => "PTT mode", "Modo PTT";
    hold => "Hold", "Pressione";
    toggle => "Toggle", "Scambio";
    busy_lock => "PTT busy lock", "Blocco PTT su occupato";
    busy_help => "While a call is coming in, PTT does not start yours.", "Mentre arriva una chiamata, il PTT non apre la tua.";
    wake_focus => "PTT wake & focus", "PTT sveglia e porta in primo piano";
    wake_help => "A bound key brings this tab forward.", "Un tasto associato porta questa scheda in primo piano.";
    onscreen => "On-screen PTT button", "Pulsante PTT a schermo";
    onscreen_help => "Turn it off to hide the big PTT and give the log more room.", "Spegnilo per nascondere il PTT grande e lasciare più spazio al registro.";
    hardware => "Hardware PTT button", "PTT hardware";
    unbound => "Tap to bind a key", "Tocca per associare un tasto";
    bound_to => "Bound to", "Associato a";
    press_key => "Press a key to bind with PTT", "Premi un tasto da associare al PTT";
    cancel => "Cancel", "Annulla";
    background => "Background PTT", "PTT in secondo piano";
    background_off => "Off. The bound key works while this tab is open.", "Spento. Il tasto associato funziona con questa scheda aperta.";
    background_on => "On. The browser still only hears the key while the tab exists.", "Acceso. Il browser sente il tasto solo finché la scheda esiste.";
    background_title => "Background key", "Tasto in secondo piano";
    background_body => "A browser page cannot use the phone accessibility service, and it cannot read the screen. The bound key is handled only inside this page. You can turn it off here at any time.", "Una pagina nel browser non usa il servizio di accessibilità del telefono e non legge lo schermo. Il tasto associato vale solo dentro questa pagina. Puoi spegnerlo qui quando vuoi.";
    continue_b => "Continue", "Continua";
    tot => "TOT", "TOT";
    tot_help => "Cuts a transmission that stays open too long.", "Taglia una trasmissione che resta aperta troppo a lungo.";
    tot_limit => "Transmission limit", "Limite di trasmissione";
    connection => "Connection", "Collegamento";
    auto_connect => "Auto-connect on start", "Connessione all'apertura";
    auto_connect_help => "Opens the last profile when you come back to this page.", "Riapre l'ultimo profilo quando torni su questa pagina.";
    auto_reconnect => "Auto-reconnect", "Riconnessione automatica";
    auto_reconnect_help => "Retries the last connected profile after a temporary connection loss.", "Riprova l’ultimo profilo connesso dopo una caduta temporanea.";
    retries => "Reconnect retries", "Tentativi di riconnessione";
    open_tg => "Open talkgroup on connect", "Apri il talkgroup alla connessione";
    open_tg_help => "Sends a short activation burst on the selected Homebrew talkgroup.", "Invia un breve burst di attivazione sul talkgroup Homebrew selezionato.";
    unlink => "Unlink with TG 4000 on change", "Sgancia con TG 4000 al cambio";
    unlink_help => "Sends TG 4000 before opening the new Homebrew talkgroup.", "Invia TG 4000 prima di aprire il nuovo talkgroup Homebrew.";
    bandwidth => "Bandwidth", "Traffico";
    data_used => "Data used", "Dati usati";
    data_help => "A local estimate of exercise airtime. No server is measured.", "Una stima locale del tempo di esercizio. Nessun server viene misurato.";
    aprs_on => "APRS beacon", "Beacon APRS";
    aprs_help => "Connects to APRS-IS with the profile callsign, locator and passcode. Reconnect to apply changes.", "Si collega ad APRS-IS con il nominativo del profilo, il locatore e il passcode. Riconnettiti per applicare le modifiche.";
    station_icon => "Station icon", "Icona stazione";
    station_ssid => "Station SSID", "SSID stazione";
    status_text => "Status text", "Testo di stato";
    status_help => "Saved with the desk. A locator is not looked up.", "Salvato nella postazione. Il locatore non viene cercato.";
    beacon_every => "Beacon every", "Beacon ogni";
    beacon_local => "Last beacon", "Ultimo beacon";
    never => "Never", "Mai";
    m1 => "1 min", "1 min";
    m5 => "5 min", "5 min";
    m10 => "10 min", "10 min";
    m30 => "30 min", "30 min";
    status_note => "Persistent status", "Stato persistente";
    status_note_help => "The page already shows the session. A browser cannot pin a phone notification the way Android does.", "La pagina mostra già la sessione. Un browser non può fissare una notifica come fa Android.";
    incoming => "Incoming call alert", "Avviso di chiamata in arrivo";
    incoming_help => "Beep, vibration, or a notification when a local call starts.", "Beep, vibrazione o una notifica quando parte una chiamata locale.";
    conn_alert => "Connection alerts", "Avvisi di collegamento";
    conn_alert_help => "A notice when the local session opens or closes.", "Un avviso quando la sessione locale si apre o si chiude.";
    alert_sound => "Alert sound", "Suono di avviso";
    vibrate => "Vibrate", "Vibrazione";
    dnd_note => "The browser follows the permission you give it. Sound and vibration apply to incoming calls.", "Il browser segue il permesso che gli dai. Suono e vibrazione valgono per le chiamate in arrivo.";
    appearance => "Appearance", "Aspetto";
    theme => "Theme", "Tema";
    light => "Light", "Chiaro";
    dark => "Dark", "Scuro";
    match_system => "System", "Sistema";
    contrast => "Color style", "Contrasto";
    soft => "Soft", "Morbido";
    hard => "Hard", "Marcato";
    language => "Language", "Lingua";
    browser_language => "Browser language", "Lingua del browser";
    keep_awake => "Keep screen awake", "Schermo sempre acceso";
    keep_awake_help => "Asks the browser to keep the screen on while this page is open.", "Chiede al browser di tenere lo schermo acceso finché questa pagina è aperta.";
    syslog => "System log", "Registro di sistema";
    message => "Message", "Messaggio";
    copy => "Copy", "Copia";
    custom_source => "Custom DMR ID source", "Sorgente ID DMR";
    custom_help => "Optional address of a JSON list. It is downloaded only when you press the button, then stored here.", "Indirizzo facoltativo di un elenco JSON. Si scarica solo quando premi il pulsante, poi resta qui.";
    save_download => "Save and download now", "Salva e scarica ora";
    manual_update => "Manual data update", "Aggiornamento manuale";
    manual_help => "Hosts and talkgroups reload the list shipped with this page. IDs come from the address above.", "Host e talkgroup ricaricano l'elenco di questa pagina. Gli ID arrivano dall'indirizzo qui sopra.";
    update_hosts => "Update hosts", "Aggiorna gli host";
    update_ids => "Update DMR IDs", "Aggiorna gli ID DMR";
    update_tgs => "Update TGs", "Aggiorna i TG";
    backup => "Backup", "Backup";
    restore => "Restore", "Ripristina";
    backup_help => "Profiles, passwords, lists and settings as a file on this computer.", "Profili, password, elenchi e impostazioni in un file su questo computer.";
    fw_ready => "Microphone ready", "Microfono pronto";
    fw_idle => "Microphone not checked", "Microfono non verificato";
    fw_blocked => "Microphone blocked", "Microfono bloccato";
    fw_mic => "Browser audio", "Audio del browser";
    vocoder_test => "Microphone test", "Prova microfono";
    vocoder_busy => "Unavailable while a call is open", "Non disponibile con una chiamata aperta";
    fw_about => "Callslot does not include MD-380 firmware. Voice is encoded by mbelib-neo in the bridge. This test only asks the browser for the microphone, then releases it.", "Callslot non include il firmware MD-380. La voce la codifica mbelib-neo nel bridge. Questa prova chiede solo il microfono al browser, poi lo rilascia.";
    about_title => "Desk and bridge", "Postazione e bridge";
    about_body => "Profiles, passwords and lists stay in this browser. When you connect, the bridge encodes voice with mbelib-neo and sends it with the Homebrew protocol to the master address in the profile. The hotspot password stays in memory for that session. Nothing is sent until you connect.", "Profili, password ed elenchi restano in questo browser. Quando ti colleghi, il bridge codifica la voce con mbelib-neo e la manda col protocollo Homebrew all'indirizzo del master nel profilo. La password dell'hotspot resta in memoria per quella sessione. Non parte nulla finché non ti colleghi.";
    search => "Search settings", "Cerca nelle impostazioni";
    no_results => "No matching setting.", "Nessuna impostazione corrispondente.";
    delete_ask => "Delete this profile?", "Eliminare questo profilo?";
    delete_b => "Delete", "Elimina";
    favourites => "Favourites", "Preferiti";
    recents => "Recents", "Recenti";
    all_list => "All", "Tutti";
    search_ph => "Search", "Cerca";
    contacts => "Contacts", "Contatti";
    add_contact => "Add contact", "Aggiungi contatto";
    contact_name => "Name", "Nome";
    use_id => "Use this ID", "Usa questo ID";
    dial_ph => "DMR ID", "ID DMR";
    agc_on => "On", "Acceso";
    agc_off => "Off", "Spento";
    alerts_on => "On", "Accesi";
    alerts_off => "Off", "Spenti";
    english => "English", "English";
    italian => "Italiano", "Italiano";
    copied => "Log copied.", "Registro copiato.";
    need_profile => "Choose a profile with a talkgroup.", "Scegli un profilo con un talkgroup.";
    need_tg => "Select a talkgroup first.", "Prima scegli un talkgroup.";
    saved => "Saved on this device.", "Salvato su questo dispositivo.";
    deleted => "Profile deleted.", "Profilo eliminato.";
    hosts_ok => "Host list reloaded.", "Elenco host ricaricato.";
    tgs_ok => "Talkgroup list reloaded.", "Elenco talkgroup ricaricato.";
    ids_ok => "DMR IDs stored in this browser.", "ID DMR salvati in questo browser.";
    ids_bad => "That file could not be read.", "Quel file non si legge.";
    no_url => "Enter an address first.", "Prima scrivi un indirizzo.";
    import_ok => "Backup restored.", "Backup ripristinato.";
    import_bad => "That backup is not a Callslot file.", "Quel backup non è un file Callslot.";
    mic_ok => "Microphone is available.", "Il microfono è disponibile.";
    mic_bad => "The browser did not open the microphone.", "Il browser non ha aperto il microfono.";
    tot_cut => "Transmission cut by the time-out.", "Trasmissione tagliata dal limite di tempo.";
    empty_dir => "No records in that file.", "Nessuna scheda in quel file.";
    col_keep => "Keep at least one column.", "Tieni almeno una colonna.";
    invalid_id => "The DMR ID is seven digits.", "L'ID DMR è di sette cifre.";
    local_session => "Local", "Locale";
    uptime => "Up", "Tempo";
    show_pw => "Show password", "Mostra password";
    hide_pw => "Hide password", "Nascondi password";
    none_yet => "Nothing heard yet.", "Ancora nessun ascolto.";
    mute => "Mute", "Silenzia";
    unmute => "Unmute", "Riattiva l'audio";
    edit => "Edit", "Modifica";
    close => "Close", "Chiudi";
    icon_mic => "Mic", "Mic";
    icon_dx => "DX", "DX";
    icon_star => "Star", "Stella";
    icon_plane => "Plane", "Aereo";
    icon_car => "Car", "Auto";
    custom_tg => "Add talkgroup number", "Aggiungi numero talkgroup";
    add => "Add", "Aggiungi";
    world => "Worldwide", "Mondo";
    europe => "Europe", "Europa";
    na => "North America", "Nord America";
    italy => "Italy", "Italia";
    italy_wide => "Italy wide", "Italia estesa";
    regional => "Regional", "Regionale";
    local_tg => "Local", "Locale";
    parrot => "Parrot (private echo)", "Parrot (eco privato)";
    unlink_tg => "Unlink", "Sgancio";
    bm_italy => "BM 2222 Italy", "BM 2222 Italia";
    bm_france => "BM 2081 France", "BM 2081 Francia";
    tgif_name => "TGIF", "TGIF";
    ipsc_name => "IPSC2", "IPSC2";
    tx_note => "TX", "TX";
    rx_note => "RX", "RX";
    open_note => "Open TG", "Apertura TG";
    unlink_note => "Unlink 4000", "Sgancio 4000";
    beacon_note => "APRS beacon stored locally", "Beacon APRS salvato in locale";
    connect_note => "Local session open", "Sessione locale aperta";
    disconnect_note => "Local session closed", "Sessione locale chiusa";
    tot_note => "TOT cut the transmission", "Il TOT ha tagliato la trasmissione";
    off => "Off", "Spento";
    on => "On", "Acceso";
    confirm => "Confirm", "Conferma";
    use_word => "Use", "Usa";
    directory => "Directory", "Elenco";
    private_empty => "No contacts yet. Dial an ID or add one.", "Nessun contatto. Componi un ID o aggiungine uno.";
    essid_bad => "ESSID is empty or a number from 1 to 99.", "L'ESSID è vuoto oppure un numero da 1 a 99.";
    name_needed => "Callsign and a 7-digit DMR ID are required.", "Servono il nominativo e un ID DMR di 7 cifre.";
}

macro_rules! languages {
    ($($variant:ident => $code:literal, $label:literal, $catalog:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Lang { $($variant,)* }

        impl Lang {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            pub fn code(self) -> &'static str {
                match self { $(Self::$variant => $code,)* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)* }
            }
        }

        pub fn t(lang: Lang) -> &'static T {
            match lang { $(Lang::$variant => &$catalog,)* }
        }
    };
}

languages! {
    Az => "az", "Azərbaycanca", include!("locales/az.rs");
    Id => "id", "Bahasa Indonesia", include!("locales/id.rs");
    Ms => "ms", "Bahasa Melayu", include!("locales/ms.rs");
    Cs => "cs", "Čeština", include!("locales/cs.rs");
    Da => "da", "Dansk", include!("locales/da.rs");
    De => "de", "Deutsch", include!("locales/de.rs");
    En => "en", "English", EN;
    Es => "es", "Español", include!("locales/es.rs");
    Fil => "fil", "Filipino", include!("locales/fil.rs");
    Fr => "fr", "Français", include!("locales/fr.rs");
    It => "it", "Italiano", IT;
    Nl => "nl", "Nederlands", include!("locales/nl.rs");
    Pl => "pl", "Polski", include!("locales/pl.rs");
    PtBr => "pt-BR", "Português (Brasil)", include!("locales/pt-BR.rs");
    Sl => "sl", "Slovenščina", include!("locales/sl.rs");
    Sv => "sv", "Svenska", include!("locales/sv.rs");
    Tr => "tr", "Türkçe", include!("locales/tr.rs");
    Bg => "bg", "Български", include!("locales/bg.rs");
    El => "el", "Ελληνικά", include!("locales/el.rs");
    Ru => "ru", "Русский", include!("locales/ru.rs");
    Th => "th", "ไทย", include!("locales/th.rs");
    Ja => "ja", "日本語", include!("locales/ja.rs");
    Zh => "zh", "简体中文", include!("locales/zh.rs");
    Ko => "ko", "한국어", include!("locales/ko.rs");
    Hi => "hi", "हिन्दी", include!("locales/hi.rs");
    Ar => "ar", "العربية", include!("locales/ar.rs");
    Kk => "kk", "Қазақша", include!("locales/kk.rs");
    Ky => "ky", "Кыргызча", include!("locales/ky.rs");
    Uz => "uz", "Oʻzbekcha", include!("locales/uz.rs");
    Tk => "tk", "Türkmençe", include!("locales/tk.rs");
    Tt => "tt", "Татарча", include!("locales/tt.rs");
    Ba => "ba", "Башҡортса", include!("locales/ba.rs");
    Ug => "ug", "ئۇيغۇرچە", include!("locales/ug.rs");
    Cv => "cv", "Чӑвашла", include!("locales/cv.rs");
}

impl Lang {
    pub fn from_browser_tag(tag: &str) -> Option<Self> {
        let primary = tag.split('-').next()?;
        if primary.eq_ignore_ascii_case("tl") {
            return Some(Self::Fil);
        }
        Self::ALL.iter().copied().find(|lang| {
            lang.code()
                .split('-')
                .next()
                .is_some_and(|code| code.eq_ignore_ascii_case(primary))
        })
    }

    pub fn direction(self) -> &'static str {
        match self {
            Self::Ar | Self::Ug => "rtl",
            _ => "ltr",
        }
    }
}

pub struct LogbookText {
    pub start: &'static str,
    pub finish: &'static str,
    pub waiting: &'static str,
    pub empty: &'static str,
    pub no_contacts: &'static str,
    pub share: &'static str,
    pub copy_failed: &'static str,
    pub share_failed: &'static str,
}

pub fn logbook(lang: Lang) -> &'static LogbookText {
    match lang {
        Lang::It => &LogbookText {
            start: "Inizia QSO",
            finish: "Fine QSO",
            waiting: "Premi il PTT per iniziare.",
            empty: "Nessun QSO salvato.",
            no_contacts: "Nessun nominativo ricevuto.",
            share: "Condividi",
            copy_failed: "Copia negli appunti non riuscita.",
            share_failed: "Condivisione non riuscita. Puoi usare Copia.",
        },
        _ => &LogbookText {
            start: "Start QSO",
            finish: "End QSO",
            waiting: "Press PTT to begin.",
            empty: "No saved QSOs.",
            no_contacts: "No callsigns received.",
            share: "Share",
            copy_failed: "Could not copy to the clipboard.",
            share_failed: "Could not share. You can use Copy.",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_catalogs_match_browser_tags_and_have_text() {
        assert_eq!(Lang::ALL.len(), 34);
        for &lang in Lang::ALL {
            assert_eq!(Lang::from_browser_tag(lang.code()), Some(lang));
            assert_complete(lang);
        }
        assert_eq!(Lang::from_browser_tag("it-CH"), Some(Lang::It));
        assert_eq!(Lang::from_browser_tag("PT-br"), Some(Lang::PtBr));
        assert_eq!(Lang::from_browser_tag("tl-PH"), Some(Lang::Fil));
        assert_eq!(Lang::from_browser_tag("zh-Hans-CN"), Some(Lang::Zh));
        assert_eq!(Lang::from_browser_tag("he-IL"), None);
        assert_eq!(Lang::Ar.direction(), "rtl");
        assert_eq!(Lang::Ug.direction(), "rtl");
        assert_eq!(Lang::En.direction(), "ltr");
        assert_eq!(serde_json::from_str::<Lang>("\"It\"").unwrap(), Lang::It);
    }
}
