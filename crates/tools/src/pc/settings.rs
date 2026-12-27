//! Opens a page of Windows Settings by the name that people use for it.

use std::time::Duration;

use crate::Answer;
use crate::risk::plain::plain;
use crate::win::{shell_open, with_limit};

/// The page as Windows calls it, and what people call it. The first name is shown.
const PAGES: &[(&str, &str)] = &[
    ("home", "home,settings,all settings"),
    ("display", "display,screen,monitor,resolution,scale,scaling,brightness"),
    ("nightlight", "night light,blue light"),
    ("display-hdr", "hdr"),
    ("display-advancedgraphics", "graphics,gpu"),
    ("sound", "sound,audio,speakers,speaker,headphones,output device,volume"),
    ("apps-volume", "volume mixer,mixer,app volume"),
    ("notifications", "notifications"),
    ("quiethours", "do not disturb,focus,focus assist,dnd"),
    ("powersleep", "power,battery,sleep,screen timeout,power mode,power and battery"),
    ("batterysaver", "energy saver,battery saver"),
    ("storagesense", "storage,storage sense,disk space"),
    ("disksandvolumes", "disks,volumes,partitions"),
    ("multitasking", "multitasking,snap,virtual desktops"),
    ("activation", "activation,product key,licence,license"),
    ("troubleshoot", "troubleshoot,troubleshooter"),
    ("recovery", "recovery,reset,reset this pc"),
    ("project", "projecting,project"),
    ("remotedesktop", "remote desktop"),
    ("clipboard", "clipboard,clipboard history"),
    ("about", "about,pc name,device name,specs,specifications,system,windows version"),
    ("optionalfeatures", "optional features"),
    ("bluetooth", "bluetooth,bluetooth devices,pair"),
    ("connecteddevices", "devices,connected devices"),
    ("printers", "printers,printer,scanner,scanners,printers and scanners"),
    ("camera", "camera,cameras,webcam"),
    ("mousetouchpad", "mouse,mouse speed,pointer speed,scroll speed"),
    ("devices-touchpad", "touchpad,touchpad gestures"),
    ("pen", "pen,stylus"),
    ("autoplay", "autoplay"),
    ("usb", "usb"),
    ("mobile-devices", "phone,mobile devices,phone link"),
    ("network-status", "network,internet,network and internet"),
    ("network-wifi", "wifi,wi fi,wlan,wireless"),
    ("network-ethernet", "ethernet,lan"),
    ("network-vpn", "vpn"),
    ("network-mobilehotspot", "mobile hotspot,hotspot"),
    ("network-airplanemode", "airplane mode,flight mode"),
    ("network-proxy", "proxy"),
    ("network-advancedsettings", "network adapters,advanced network"),
    ("datausage", "data usage"),
    ("personalization", "personalization,personalisation"),
    ("personalization-background", "background,wallpaper,desktop background"),
    ("personalization-colors", "colors,colours,dark mode,light mode,accent color,accent colour,transparency"),
    ("themes", "themes,theme,desktop icons"),
    ("lockscreen", "lock screen"),
    ("personalization-textinput", "text input,touch keyboard"),
    ("personalization-start", "start menu,start"),
    ("taskbar", "taskbar"),
    ("fonts", "fonts,font"),
    ("appsfeatures", "apps,installed apps,uninstall,programs,apps and features"),
    ("defaultapps", "default apps,default browser,default programs,file types"),
    ("startupapps", "startup apps,startup,autostart"),
    ("yourinfo", "account,accounts,your info,profile picture"),
    ("signinoptions", "sign in options,sign in,password,pin,windows hello,fingerprint"),
    ("emailandaccounts", "email accounts,email"),
    ("otherusers", "other users,family,users"),
    ("backup", "backup,windows backup,sync"),
    ("workplace", "work or school,work account,school account"),
    ("savedpasskeys", "passkeys"),
    ("dateandtime", "date and time,date,time,time zone,clock"),
    ("regionlanguage", "language,languages,region,language and region,keyboard layout"),
    ("typing", "typing,autocorrect,spelling"),
    ("gaming-gamebar", "game bar,gaming,xbox"),
    ("gaming-gamemode", "game mode"),
    ("gaming-gamedvr", "captures,game recording"),
    ("easeofaccess", "accessibility,ease of access"),
    ("easeofaccess-display", "text size,font size,bigger text"),
    ("easeofaccess-visualeffects", "visual effects,animations,animation effects"),
    ("easeofaccess-mousepointer", "mouse pointer,pointer size,cursor,cursor size"),
    ("easeofaccess-magnifier", "magnifier"),
    ("easeofaccess-colorfilter", "color filters,colour filters,color blind,colour blind"),
    ("easeofaccess-highcontrast", "contrast themes,contrast,high contrast"),
    ("easeofaccess-narrator", "narrator,screen reader"),
    ("easeofaccess-audio", "mono audio,hearing"),
    ("easeofaccess-closedcaptioning", "captions,subtitles,live captions"),
    ("easeofaccess-speechrecognition", "voice access,speech recognition,dictation"),
    ("easeofaccess-keyboard", "keyboard,sticky keys,on screen keyboard,filter keys"),
    ("privacy", "privacy,privacy and security"),
    ("privacy-location", "location"),
    ("privacy-webcam", "camera access,camera privacy,camera permissions"),
    ("privacy-microphone", "microphone,microphone access,mic"),
    ("search", "search"),
    ("windowsdefender", "windows security,security,antivirus,defender,firewall"),
    ("deviceencryption", "device encryption,encryption"),
    ("findmydevice", "find my device"),
    ("developers", "for developers,developer,developer mode"),
    ("windowsupdate", "windows update,update,updates"),
    ("windowsupdate-history", "update history"),
    ("windowsupdate-activehours", "active hours"),
    ("windowsinsider", "insider,insider program"),
];

/// Opens a page. It comes up as a window, because that is what was asked for.
pub fn open(words: &str) -> Answer {
    let (link, name) = page(words)?;
    match with_limit(Duration::from_secs(10), move || shell_open(&link)) {
        Some(Ok(())) => Ok(format!("Opened Settings at {name}.")),
        Some(Err(e)) => Err(format!("Settings did not open. {}", e.message())),
        None => Err("Windows is taking very long to open Settings. It may still come up.".into()),
    }
}

/// The link and the shown name of the page that is meant.
fn page(words: &str) -> Result<(String, String), String> {
    if let Some(page) = words.trim().to_lowercase().strip_prefix("ms-settings:") {
        // Some pages take extras like ?ssid=home. Nothing else has any business here.
        let is_fine = page.chars().all(|c| c.is_ascii_alphanumeric() || "-_?=&.%".contains(c));
        return if is_fine { Ok((format!("ms-settings:{page}"), page.to_string())) } else { Err("That is not a link to a Settings page.".into()) };
    }
    let wanted = plain(words);
    let words = telling_words(&wanted);
    // The longest name that fits wins, and of two equal ones the first in the request.
    let fits = |name: &str| {
        let parts = telling_words(name);
        let at = words.windows(parts.len()).position(|part| part == parts)?;
        Some((parts.len(), std::cmp::Reverse(at)))
    };
    let best = PAGES.iter().filter_map(|(page, list)| Some((list.split(',').filter_map(fits).max()?, page, list))).max_by_key(|(score, ..)| *score);
    match best {
        Some((_, page, list)) => Ok((format!("ms-settings:{page}"), list.split(',').next().unwrap_or(page).to_string())),
        None => Err("There is no Settings page with that name. Some that exist: bluetooth, wifi, display, sound, battery, storage, apps, default apps, startup apps, wallpaper, dark mode, taskbar, language, privacy, windows update.".into()),
    }
}

/// Leaves out what says nothing about the page: "open my Bluetooth settings".
fn telling_words(text: &str) -> Vec<&str> {
    let words: Vec<&str> = text.split(' ').filter(|w| !matches!(*w, "" | "the" | "page" | "open" | "windows" | "my")).collect();
    if words.len() > 1 { words.into_iter().filter(|w| *w != "settings").collect() } else { words }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_found_by_everyday_names() {
        for (words, wanted) in [
            ("bluetooth", "bluetooth"),
            ("Bluetooth settings", "bluetooth"),
            ("open the Wi-Fi page", "network-wifi"),
            ("dark mode", "personalization-colors"),
            ("default browser", "defaultapps"),
            ("battery saver", "batterysaver"),
            ("battery", "powersleep"),
            ("Windows Update", "windowsupdate"),
            ("update history", "windowsupdate-history"),
            ("camera access", "privacy-webcam"),
            ("camera", "camera"),
            ("mouse pointer size", "easeofaccess-mousepointer"),
            ("change my password", "signinoptions"),
            ("settings", "home"),
            ("Privacy & security", "privacy"),
            ("Power & battery", "powersleep"),
            ("ms-settings:taskbar", "taskbar"),
            ("MS-Settings:network-wifi?activationSource=x", "network-wifi?activationsource=x"),
        ] {
            assert_eq!(page(words).unwrap().0, format!("ms-settings:{wanted}"), "{words}");
        }
        for words in ["", "zzz", "ms-settings:x y", "ms-settings:\\\\server\\share"] {
            assert!(page(words).is_err(), "{words}");
        }
    }

    #[test]
    fn every_name_leads_to_its_own_page() {
        for (link, list) in PAGES {
            for name in list.split(',') {
                assert_eq!(page(name).unwrap().0, format!("ms-settings:{link}"), "{name}");
            }
        }
    }
}
