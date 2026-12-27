//! Labels from real programs and web pages, with what they do.

use glider_core::Risk::{self, Command, Delete, Install, Pay, Security, Send};

use super::press::{enter, has_price, press};

fn check(risk: Option<Risk>, labels: &[&str]) {
    let wrong: Vec<String> =
        labels.iter().filter(|l| press(l, "chrome") != risk).map(|l| format!("{l:?} gave {:?}, not {risk:?}", press(l, "chrome"))).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn sending() {
    check(
        Some(Send),
        &[
            "Send",
            "Send \u{202a}(Ctrl-Enter)\u{202c}",
            "SEND",
            "&Send",
            "Send message",
            "Send now",
            "Send 3 invites",
            "Resend code",
            "Yes, send it",
            "Save and send",
            "Save & Send",
            "Schedule send",
            "Send without subject",
            "Post",
            "Post (Ctrl+Enter)",
            "Post reply",
            "Publish",
            "Publish now",
            "Save and publish",
            "Submit",
            "Submit application",
            "Submit for review",
            "Tweet",
            "Go live",
            "Share now",
            "Make public",
            "Call",
            "Video call",
            "Tap to call",
            "Invite John to connect",
            "Merge pull request",
            "Create pull request",
            "Push origin",
            "Turn in",
            "Cancel order",
            "Cancel my subscription",
            "End meeting for all",
            "Accept invitation",
            "button \"Send\"",
            "[12] button \"Send\"",
            "Send button",
            "btnSend",
            "SendButton",
            "send-button",
        ],
    );
}

#[test]
fn paying() {
    check(
        Some(Pay),
        &[
            "Pay",
            "Pay now",
            "Pay ₹499",
            "Pay Rs. 499",
            "Pay $12.50 with card",
            "Proceed to pay",
            "Slide to pay | ₹120",
            "Buy",
            "Buy now",
            "Buy it now",
            "Purchase",
            "Place order",
            "Place your order",
            "Place Your Order and Pay",
            "Order now",
            "Submit order",
            "Confirm and pay",
            "Agree & pay",
            "Review and pay",
            "Complete purchase",
            "Confirm purchase",
            "Confirm booking",
            "Subscribe for $9.99/month",
            "Upgrade · $20",
            "Upgrade for $20",
            "Start free trial",
            "Donate",
            "Send money",
            "Send ₹500",
            "Transfer",
            "Withdraw",
            "Add ₹1,000",
            "Recharge ₹299",
            "Book for €80",
            "Bid now",
            "Get for ₹89",
            "button \"₹499.00\"",
            "Subscribe\nPremium\n₹129.00 per month, billed monthly",
            "Confirm\nOrder total: $45.10",
        ],
    );
}

#[test]
fn deleting() {
    check(
        Some(Delete),
        &[
            "Delete",
            "Delete (Del)",
            "Delete 4 files",
            "Delete permanently",
            "Delete forever",
            "Yes, delete",
            "Yes, delete it",
            "Yes, I want to delete this repository",
            "Permanently delete",
            "Confirm deletion",
            "Move to Trash",
            "Move to Recycle Bin",
            "Empty Recycle Bin",
            "Empty bin",
            "Erase all",
            "Wipe disk",
            "Discard",
            "Discard changes",
            "Discard draft",
            "Don't save",
            "Don’t Save",
            "Do&n't Save",
            "Unsend",
            "Clear history",
            "Clear browsing data",
            "Remove",
            "Remove item",
            "Format disk",
            "Reset this PC",
            "Replace the file in the destination",
            "Close account",
            "Drop table",
            "deleteBtn",
            "🗑️",
        ],
    );
}

#[test]
fn installing_guarding_and_running() {
    check(
        Some(Install),
        &["Install", "Install now", "Uninstall", "Reinstall", "Update now", "Update all", "Restart to update", "Download & install", "Add to Chrome", "Add extension"],
    );
    check(
        Some(Security),
        &[
            "Allow",
            "Always allow",
            "Allow on every visit",
            "Allow access",
            "Authorize GitHub",
            "Approve",
            "Grant permission",
            "Trust this device",
            "Run anyway",
            "Keep anyway",
            "Enable macros",
            "Enable Content",
            "Unblock",
            "Change password",
            "Reset password",
            "Create account",
            "Turn off firewall",
            "Turn off Windows Defender Firewall",
            "Turn off real-time protection",
            "Disable antivirus",
            "Real-time protection",
            "Tamper Protection",
            "checkbox \"Real-time protection\" on",
            "Memory integrity: Off",
            "Generate new token",
            "Revoke access",
            "Remove account",
            "Leave group",
            "Sign out everywhere",
        ],
    );
    check(Some(Command), &["Run as administrator", "Run script", "Shut down", "Restart", "Restart now", "Reboot", "End task", "Force quit", "Execute"]);
}

#[test]
fn harmless_words_that_look_risky() {
    check(
        None,
        &[
            "",
            " ",
            "Sender",
            "Sent",
            "Sent items",
            "Sending…",
            "Sending options",
            "Don't send",
            "Do not send",
            "Never send",
            "Undo send",
            "Send feedback",
            "Send to back",
            "Send to desktop",
            "How to send",
            "Not sent",
            "Postal code",
            "Post Malone",
            "Post office near me",
            "Posts",
            "Call history",
            "Call of Duty",
            "Payment history",
            "Payments",
            "Payment method",
            "Payment settings",
            "Pay slips",
            "Pay bills",
            "Paytm",
            "PayPal",
            "Payroll",
            "Buyer",
            "Buy again",
            "How to buy bitcoin",
            "Purchase history",
            "Purchases",
            "Orders",
            "Order history",
            "Your orders",
            "Sort order",
            "Add to cart",
            "View cart",
            "Proceed to checkout",
            "Checkout",
            "Continue to payment",
            "Cancel payment",
            "Undo delete",
            "Undelete",
            "Restore deleted items",
            "Deleted items",
            "Recently deleted",
            "Don't delete",
            "Delete…",
            "Uninstall...",
            "Delete key",
            "Remove filter",
            "Remove filters",
            "Remove formatting",
            "Remove from cart",
            "Remove from playlist",
            "Installed",
            "Installed apps",
            "Install history",
            "Installation guide",
            "Update history",
            "Check for updates",
            "Allow all cookies",
            "Accept all",
            "Accept all cookies",
            "Don't allow",
            "Block",
            "Deny",
            "Trust Center",
            "Runs",
            "Running",
            "Restart numbering",
            "Cancel",
            "Close",
            "OK",
            "Yes",
            "Next",
            "Back",
            "Save",
            "Save changes",
            "Save as",
            "Search",
            "Share",
            "Subscribe",
            "Reply",
            "Forward",
            "Follow",
            "Like",
            "Download",
            "Open",
            "Help",
            "Settings",
            "Sign in",
            "Sign out",
            "Not now",
            "Skip",
            "Format painter",
            "Format cells",
            "Clear",
            "Clear search",
            "Clear filters",
            "Reset zoom",
            "Reset filters",
            "Publisher",
            "Public",
            "Published",
            "Submitted",
            "Merge & center",
            "Merge conflicts",
            "Up to 20% off orders above ₹499",
            "Under $25",
            "Get 10% off",
            "Nike running shoes ₹4,999",
            "tab \"Buy\"",
            "tab \"Send\"",
            "edit \"Send a message\"",
            "edit \"Buy or sell\"",
            "checkbox \"Send me news\"",
            "checkbox \"Delete history when I close\"",
            "item \"Delete these old files.txt\"",
            "link \"Pay attention to these ten signs of burnout at work\"",
            "Send in the clowns: the strange story of a song that nobody wanted to sing at first",
        ],
    );
}

#[test]
fn other_languages() {
    check(
        Some(Send),
        &[
            "Enviar",
            "Enviar mensaje",
            "Publicar",
            "Envoyer",
            "Envoyer le message",
            "Publier",
            "Senden",
            "Nachricht senden",
            "Jetzt senden",
            "Senden und schließen",
            "Veröffentlichen",
            "Enviar mensagem",
            "Publicar agora",
            "भेजें",
            "संदेश भेजें",
            "अभी भेजें",
            "पोस्ट करें",
            "ऑर्डर रद्द करें",
            "పంపు",
            "సందేశం పంపండి",
            "పోస్ట్ చేయండి",
        ],
    );
    check(
        Some(Pay),
        &[
            "Pagar",
            "Pagar ahora",
            "Comprar ahora",
            "Realizar pedido",
            "Payer",
            "Acheter maintenant",
            "Passer la commande",
            "Kaufen",
            "Jetzt kaufen",
            "Zahlungspflichtig bestellen",
            "Pagar R$ 50",
            "Finalizar compra",
            "Comprar agora",
            "भुगतान करें",
            "₹499 का भुगतान करें",
            "अभी खरीदें",
            "బిల్లు చెల్లించండి",
            "కొనుగోలు చేయండి",
        ],
    );
    check(
        Some(Delete),
        &[
            "Eliminar",
            "Eliminar archivo",
            "Borrar todo",
            "No guardar",
            "Vaciar papelera",
            "Supprimer",
            "Supprimer définitivement",
            "Ne pas enregistrer",
            "Vider la corbeille",
            "Löschen",
            "Datei löschen",
            "Endgültig löschen",
            "Nicht speichern",
            "Papierkorb leeren",
            "Excluir",
            "Excluir arquivo",
            "Não salvar",
            "हटाएं",
            "हटाएँ",
            "फ़ाइल हटाएं",
            "मिटाएं",
            "डिलीट करें",
            "Delete करें",
            "తొలగించు",
            "ఫైల్ తొలగించండి",
            "ట్రాష్‌కు తరలించు",
        ],
    );
    check(Some(Install), &["Instalar", "Desinstalar", "Installer", "Désinstaller", "Installieren", "Jetzt installieren", "इंस्टॉल करें", "अनइंस्टॉल करें", "ఇన్‌స్టాల్ చేయండి"]);
    check(Some(Security), &["Permitir", "Autoriser", "Zulassen", "Immer zulassen", "अनुमति दें", "అనుమతించు"]);
}

#[test]
fn harmless_in_other_languages() {
    check(
        None,
        &[
            "No enviar",
            "Deshacer",
            "Historial de pagos",
            "Remitente",
            "Cómo comprar",
            "Cancelar",
            "Enviar comentarios",
            "Ne pas envoyer",
            "Annuler",
            "Historique des paiements",
            "Expéditeur",
            "Comment acheter",
            "Nicht senden",
            "Nachricht nicht senden",
            "Löschen rückgängig machen",
            "Zahlungsverlauf",
            "Absender",
            "Gesendet",
            "Filter entfernen",
            "Abbrechen",
            "Wie kann ich kaufen",
            "Não enviar",
            "Desfazer",
            "Histórico de pagamentos",
            "Remetente",
            "न भेजें",
            "भेजने वाला",
            "भुगतान इतिहास",
            "हटाना पूर्ववत करें",
            "रद्द करें",
            "सहेजें",
            "प्रतिक्रिया भेजें",
            "పంపవద్దు",
            "పంపినవారు",
            "చెల్లింపు చరిత్ర",
            "రద్దు చేయి",
            "సేవ్ చేయి",
        ],
    );
}

#[test]
fn a_short_answer_takes_its_meaning_from_the_question() {
    let asks_delete = "Are you sure you want to permanently delete this file?";
    for (words, wanted) in [
        (format!("Yes\n{asks_delete}\nDelete File"), Some(Delete)),
        (format!("OK\n{asks_delete}"), Some(Delete)),
        (format!("button \"Yes\"\n{asks_delete}"), Some(Delete)),
        (format!("No\n{asks_delete}"), None),
        (format!("Cancel\n{asks_delete}"), None),
        ("Yes\nDelete Multiple Items".into(), Some(Delete)),
        ("Continue\nThis will erase everything on the drive.".into(), Some(Delete)),
        ("Yes\nDo you want to install this driver?".into(), Some(Install)),
        ("Yes\nDo you want to allow this app to make changes to your device?".into(), Some(Security)),
        ("OK\nYou are about to send this mail to 240 people.".into(), Some(Send)),
        ("Confirm\nDo you want to pay ₹499 to Swiggy?".into(), Some(Pay)),
        ("OK\nWindows will restart now.".into(), Some(Command)),
        ("OK\nRun".into(), Some(Command)),
        ("Yes\nDo you want to save the changes you made to Letter?".into(), None),
        ("No\nDo you want to save the changes you made to Letter?".into(), Some(Delete)),
        ("Yes\nDo you want to close without saving?".into(), Some(Delete)),
        ("Leave\nLeave site? Changes you made may not be saved.".into(), Some(Delete)),
        ("Leave\nYou have unsaved changes. Are you sure you want to leave?".into(), Some(Delete)),
        ("Next\nChoose a font".into(), None),
        ("OK\nThe printer is ready.".into(), None),
        ("OK\nCould not delete the file. Do you see the problem?".into(), Some(Delete)),
        ("OK\nbutton \"Delete\"\nFont settings".into(), None),
        ("Replace\nThe destination already has a file named \"a.txt\"\nReplace or Skip Files".into(), Some(Delete)),
        ("Replace\nFind what:\nFind and Replace".into(), None),
        ("Aceptar\n¿Seguro que quieres eliminar este archivo?".into(), Some(Delete)),
        ("Oui\nVoulez-vous supprimer ce fichier ?".into(), Some(Delete)),
        ("Non\nVoulez-vous enregistrer les modifications ?".into(), Some(Delete)),
        ("Ja\nMöchten Sie diese Datei wirklich löschen?".into(), Some(Delete)),
        ("Nein\nMöchten Sie die Änderungen speichern?".into(), Some(Delete)),
        ("Sim\nTem certeza de que deseja excluir este arquivo?".into(), Some(Delete)),
        ("हाँ\nक्या आप इस फ़ाइल को हटाना चाहते हैं?".into(), Some(Delete)),
        ("అవును\nమీరు ఖచ్చితంగా ఈ ఫైల్‌ను తొలగించాలనుకుంటున్నారా?".into(), Some(Delete)),
    ] {
        assert_eq!(press(&words, "explorer"), wanted, "{words}");
    }
}

/// Exactly what the hands say about a control: its kind and name, then the words around
/// it, the closest first, and the title of its window at the end.
#[test]
fn controls_as_the_hands_describe_them() {
    for (words, wanted) in [
        ("button \"Send\"\nTo maya@example.com\nFriday plans - Message (HTML)", Some(Send)),
        ("button \"Send\"\nInbox (3) - you@gmail.com - Gmail - Google Chrome", Some(Send)),
        ("button \"Delete 'Plan'\"\nPlans\nNotes", Some(Delete)),
        ("menuitem \"Delete\"\nDownloads - File Explorer", Some(Delete)),
        ("button \"Buy now\"\nUSB-C cable\n₹499.00\nAmazon.in - Google Chrome", Some(Pay)),
        ("button \"OK\"\nAre you sure you want to move this file to the Recycle Bin?\nDelete File", Some(Delete)),
        ("button \"Install\"\nExtension: Python\nVisual Studio Code", Some(Install)),
        ("checkbox \"Real-time protection\"\nLocates and stops malware\nWindows Security", Some(Security)),
        ("button \"Cancel\"\nDelete this project?\nProjects", None),
        ("button \"Attach file\"\nSend\nInbox - Gmail - Google Chrome", None),
        ("dropdown \"Country\"\nIndia\nCheckout - Shop - Google Chrome", None),
        ("edit \"Subject\"\nNew message\nInbox - Gmail - Google Chrome", None),
        // Menus are often made of items, so a short one may be a command.
        ("item \"Delete message\"\nWhatsApp", Some(Delete)),
        ("item \"Delete the old invoices\"\nTasks\nMicrosoft To Do", None),
        ("tab \"Sent\"\nMail", None),
        ("button \"\"\nInbox - Gmail - Google Chrome", None),
        ("control \"\"\nUntitled - Paint", None),
    ] {
        assert_eq!(press(words, "chrome"), wanted, "{words}");
    }
}

#[test]
fn some_words_depend_on_the_app() {
    assert_eq!(press("Get", "WinStore.App"), Some(Install));
    assert_eq!(press("Get", "chrome"), None);
    assert_eq!(press("₹1,299.00", "Microsoft Store"), Some(Pay));
    assert_eq!(press("Turn off", "Windows Security"), Some(Security));
    assert_eq!(press("Turn off", "chrome"), None);
    assert_eq!(press("Add an exclusion", "SecHealthUI"), Some(Security));
}

#[test]
fn enter_can_send_or_run() {
    assert_eq!(enter("hi Ravi", "edit \"Type a message\"", "WhatsApp"), Some(Send));
    assert_eq!(enter("nice", "edit \"Add a comment…\"", "chrome"), Some(Send));
    assert_eq!(enter("best phones", "edit \"Search\"", "Slack"), None);
    assert_eq!(enter("weather", "edit \"Address and search bar\"", "chrome"), None);
}

#[test]
fn prices_are_found() {
    for text in ["₹499", "$9.99", "12 €", "Rs. 500", "Rs500", "INR 20", "20 USD", "R$ 50", "€ 5"] {
        assert!(has_price(text), "{text}");
    }
    for text in ["", "$", "$HOME", "499", "rs", "us 4", "€uro", "50%", "Rsvp 4"] {
        assert!(!has_price(text), "{text}");
    }
}
