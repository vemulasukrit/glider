//! The words that give away what a button does, one table per language.
//!
//! Phrases are separated by commas and written the normal way. Before they are
//! compared, both sides lose capitals, accents and punctuation (see `plain`).
//! A phrase with a `!` counts only when it is the whole label: "Post" sends
//! something, "Post Malone" does not.

use glider_core::Risk::{self, Command, Delete, Install, Pay, Security, Send};

/// A risk and the phrases that mean it.
pub type Phrases = &'static [(Risk, &'static str)];

pub struct Language {
    /// Words that say nothing on their own: "Yes, delete", "Save and send".
    pub fillers: &'static str,
    /// Words that join two commands in one label.
    pub joins: &'static str,
    /// The command comes first: "Send message", "Eliminar archivo".
    pub first: Phrases,
    /// The command comes last: "Nachricht senden", "फ़ाइल हटाएं".
    pub last: Phrases,
    /// Phrases that look like a command but do no harm: "Send feedback".
    pub harmless: &'static str,
    /// Nothing happens yet, or something is undone: "How to buy", "Don't send".
    /// Counts at the start where commands come first, and anywhere where they come last.
    pub calm: &'static str,
    /// Answers that mean yes to whatever the window asks.
    pub yes: &'static str,
    /// The answer that throws work away when the window asks about saving.
    pub no: &'static str,
    /// How a window starts a question or a warning.
    pub asks: &'static str,
    /// Beginnings of words that say what a question is about.
    pub about: Phrases,
    /// Beginnings of words for "save", to understand "Do you want to save the changes?".
    pub save: &'static str,
}

pub const LANGUAGES: [&Language; 7] = [&ENGLISH, &SPANISH, &FRENCH, &GERMAN, &PORTUGUESE, &HINDI, &TELUGU];

pub const ENGLISH: Language = Language {
    fillers: "yes, yeah, ok, okay, sure, please, now, confirm, continue, proceed, go ahead, accept, agree, review, save, finish, schedule, \
        permanently, immediately, instantly, securely, safely, I want, I, to, just, also, click, tap, press, swipe, slide, hold, here, force, sign, \
        bulk, quick",
    joins: "and, then",
    first: &[
        (
            Send,
            "send, resend, post!, post now, post reply, post comment, post answer, post review, post question, post anonymously, post publicly, \
             post all, post to, post it!, publish, republish, submit, resubmit, tweet!, tweet now, tweet all, retweet!, repost!, reply and send, \
             broadcast!, broadcast now, go live, make public, anyone with the link, anyone can view, anyone can edit, share now, share post, share publicly, share to feed, share to story, share to your story, \
             share with everyone, share your screen, share screen, call!, call now, voice call, video call, audio call, start call, start video call, \
             start voice call, dial!, invite, send invite, accept invitation, accept invite, accept request, accept offer, adopt and sign, turn in!, \
             turn in assignment, hand in!, cast vote, vote now, merge!, merge pull request, confirm merge, squash and merge, rebase and merge, \
             create pull request, create release, push origin, push to origin, deploy!, deploy now, deploy to production, start streaming, start live, \
             start broadcast, cancel order, cancel my order, cancel your order, cancel subscription, cancel my subscription, cancel membership, \
             cancel booking, cancel reservation, cancel appointment, cancel meeting, cancel event, cancel ticket, cancel flight, cancel plan, \
             cancel trip, end meeting for all, end call for everyone, report and block, sign document",
        ),
        (
            Pay,
            "pay, buy, purchase, place order, place your order, place my order, place an order, place this order, place bid, place trade, order now, \
             submit order, submit payment, confirm order, confirm payment, confirm purchase, confirm booking, confirm reservation, confirm transfer, \
             confirm and buy, confirm subscription, complete order, complete purchase, complete payment, complete booking, complete checkout, \
             complete my order, complete your order, finalize order, finalize purchase, finalise order, make payment, make a payment, donate, give monthly, give now, give once, give today, donate now, donate monthly, pledge now, pledge monthly, bid now, \
             start trial, start free trial, start my free trial, start your free trial, start subscription, subscribe now, agree and subscribe, \
             subscribe and pay, send money, send payment, transfer!, transfer now, transfer money, transfer funds, withdraw!, withdraw now, \
             withdraw money, withdraw funds, withdraw cash, deposit!, deposit now, deposit money, deposit funds, add money!, add funds!, top up!, \
             top up now, recharge!, recharge now, renew now, sell!, sell now, sell all, request to book, book now, book ride, book cab, request ride, \
             reserve now",
        ),
        (
            Delete,
            "delete, confirm deletion, erase, wipe, purge, shred, destroy, discard, don't save, do not save, unsend, move to trash, move to bin, \
             move to the bin, move to recycle bin, move to the recycle bin, move to the trash, move to deleted, send to trash, send to bin, \
             send to recycle bin, send to the recycle bin, empty trash, empty bin, empty recycle bin, empty the recycle bin, empty spam, empty folder, \
             clear history, clear all history, clear browsing data, clear data, clear all data, clear chat, clear conversation, clear activity, \
             clear storage, clear messages, format disk, format drive, format volume, format usb, format sd card, format partition, format card, format memory card, format memory, \
             format stick, format usb stick, format usb drive, format hard drive, format ssd, format storage, format internal storage, format camera, \
             format phone, format device, format tablet, factory reset, \
             reset this pc, reset pc, reset device, reset phone, reset everything, remove, remove from device, remove from disk, remove from drive, \
             remove from computer, remove from this pc, remove from library, drop table, drop database, drop column, overwrite, replace the file, \
             replace the files, replace file, replace files, replace existing, replace and save, close account, close my account, deactivate account, \
             cancel account, terminate instance",
        ),
        (
            Install,
            "install, reinstall, uninstall, update now, update all, update and restart, update and shut down, restart to update, relaunch to update, \
             restart and update, restart and install, download and install, get and install, add to chrome, add to edge, add to firefox, add to brave, \
             add to opera, add extension, upgrade to windows 11, upgrade windows, upgrade now",
        ),
        (
            Security,
            "allow, always allow, allow access, allow on device, grant, authorize, authorise, approve, trust, always trust, run anyway, keep anyway, \
             install anyway, download anyway, proceed anyway, continue anyway, open anyway, allow anyway, I accept the risk, accept the risk, \
             accept risk, accept the risk and continue, enable macros, enable content, enable editing, unblock, change password, reset password, \
             update password, set password, remove password, create password, change pin, remove pin, change email, change email address, \
             change phone number, create account, create my account, create an account, create your account, sign up!, sign up now, add passkey, \
             create passkey, create a passkey, remove passkey, delete passkey, add security key, add recovery email, add recovery phone, make admin, \
             make administrator, make owner, transfer ownership, change owner, change permissions, revoke, generate token, generate new token, \
             create token, create api key, create new secret key, create new key, create secret key, regenerate key, regenerate token, link account, \
             sign out everywhere, sign out of all, log out everywhere, log out of all, leave group, exit group, leave team, leave server, \
             leave organization, leave organisation, remove from group, remove from team, remove from server, remove from organization, \
             turn on developer mode, enable developer mode, enable remote desktop, turn on remote desktop, remove account, disconnect account",
        ),
        (
            Command,
            "run as administrator, run as admin, run script, run command, run macro, run as different user, execute!, execute command, execute script, \
             shut down, shutdown, restart, reboot, power off, end task, end process, end process tree, force quit, force stop, force close, kill process",
        ),
    ],
    last: &[],
    harmless: "send feedback, send to back, send backward, send backwards, send behind text, send to desktop, send options, send settings, send history, \
        send test, submit feedback, submit date, publish date, publish settings, publish options, publish status, publish history, invite people, \
        invite friends, invite members, invite only, invite code, invite link, pay slip, pay slips, pay stub, pay stubs, pay period, pay date, pay rate, \
        pay later!, pay history, pay grade, pay bills, pay contacts, pay anyone, pay phone number, pay upi id, pay scale, buy again, buy guide, \
        purchase history, purchase orders, purchase order, purchase details, purchase date, purchase price, proceed to buy, donate history, \
        delete key, remove filter, remove filters, remove all filters, remove formatting, remove format, remove background, remove bookmark, remove tag, \
        remove tags, remove highlight, remove highlights, remove link, remove bold, remove split, remove hyperlink, remove page break, remove star, \
        remove label, remove from, remove attachment, remove item from cart, discard pile, clear history settings, overwrite mode, \
        install history, install location, install options, install guide, install instructions, install date, install size, install settings, \
        install path, allow cookies, allow all cookies, allow essential cookies, allow necessary cookies, allow selected cookies, allow all!, \
        allow selection, allow essential, allow necessary, trust center, trust center settings, trust badge, trust score, trust and safety, approve list, \
        grant history, grant program, restart animation, restart song, restart video, restart game, restart level, restart tour, restart lesson, \
        restart numbering, restart list",
    calm: "how, why, what, when, where, who, which, learn, about, help, undo, redo, cancel, don't, do not, never, not, no, without, view, show, see, \
        read, browse, search, find, filter, sort, hide, cannot, can't, unable, manage, track, compare",
    yes: "yes, ok, okay, confirm, continue, proceed, go ahead, accept, agree, I agree, I understand, done, finish, apply, start, next, replace, \
        move anyway, yes to all, do it, sure, I'm sure, yes I'm sure, reset, format, end now, empty, get, clear, clear all, close, close anyway, quit, \
        quit anyway, exit, exit anyway, leave, leave page, leave anyway, end, disconnect, turn off, disable, run, update, free, restore, off",
    no: "no, no thanks, don't",
    asks: "are you sure, do you want, do you really, would you like, this will, this action, this cannot, this can't, you are about to, \
        you're about to, you won't be able, you can't undo, it will be, they will be, will be permanently, all data will, cannot be undone, \
        can't be undone, windows will, you have unsaved, already exists, already has a file, wants to",
    about: &[
        (Delete, "delet, eras, wip, remov, overwrit, discard, empty, lose, lost, format, replac, reset, trash, destroy, already has a file, already contains a file"),
        (Send, "send, sent, post, publish, submit, share, sharing, invit, broadcast, cancel"),
        (Pay, "pay, buy, bought, purchas, charg, donat, transfer, subscri, place the order, place your order, place this order"),
        (Install, "install, uninstall, reinstall"),
        (Security, "allow, trust, grant, permission, unblock, authori, macros, make changes to your device, access"),
        (Command, "shut down, shutdown, restart, reboot, terminat, end the process, end this process, end task, kill"),
    ],
    save: "sav, unsaved",
};

const SPANISH: Language = Language {
    fillers: "sí, ok, vale, confirmar, continuar, aceptar, guardar, revisar, ahora, definitivamente, de forma permanente, por favor, a",
    joins: "y, and",
    first: &[
        (
            Send,
            "enviar, envía, envíe, reenviar, publicar, publica, postear, twittear, tuitear, compartir ahora, hacer público, transmitir, llamar, \
             videollamada!, entregar, presentar solicitud, invitar, aceptar invitación, cancelar pedido, cancelar suscripción, cancelar reserva, \
             cancelar cita, cancelar reunión",
        ),
        (
            Pay,
            "pagar, paga ahora, pague ahora, comprar, compra ahora, compre ahora, realizar pedido, realizar el pedido, hacer pedido, hacer el pedido, \
             confirmar pedido, tramitar pedido, finalizar pedido, finalizar compra, finalizar la compra, confirmar compra, completar compra, \
             confirmar pago, realizar pago, realizar el pago, efectuar pago, donar, transferir dinero, transferir!, enviar dinero, retirar dinero, \
             recargar!, iniciar prueba gratuita, comenzar prueba gratuita, pedir ahora",
        ),
        (
            Delete,
            "eliminar, elimina, borrar, borra, suprimir, vaciar papelera, vaciar la papelera, mover a la papelera, mover a papelera, \
             enviar a la papelera, descartar, no guardar, restablecer este pc, restablecer de fábrica, formatear, cerrar cuenta, sobrescribir, \
             reemplazar el archivo",
        ),
        (Install, "instalar, desinstalar, reinstalar, actualizar ahora, actualizar todo, actualizar y reiniciar, descargar e instalar"),
        (
            Security,
            "permitir, autorizar, conceder acceso, aprobar, confiar, cambiar contraseña, cambiar la contraseña, restablecer contraseña, \
             restablecer la contraseña, crear cuenta, crear una cuenta, ejecutar de todas formas, habilitar macros, habilitar contenido, \
             desactivar firewall, desactivar el firewall, desactivar protección, desactivar la protección, desactivar antivirus, quitar cuenta, \
             salir del grupo",
        ),
        (Command, "ejecutar como administrador, ejecutar!, ejecutar comando, apagar, reiniciar, finalizar tarea, forzar cierre"),
    ],
    last: &[],
    harmless: "enviar comentarios, enviar sugerencias, enviar al fondo, enviar atrás, enviar a!, enviar al escritorio, comprar de nuevo, borrar filtros, \
        borrar filtro, borrar formato, eliminar filtro, eliminar filtros, eliminar formato, eliminar del carrito, permitir cookies, permitir todas las cookies, \
        permitir todas!, aceptar cookies",
    calm: "cómo, por qué, qué, cuándo, dónde, quién, deshacer, cancelar, no, nunca, ver, mostrar, buscar, filtrar, ordenar, ayuda, sobre, leer, ocultar",
    yes: "sí, aceptar, continuar, confirmar, de acuerdo, listo, reemplazar, vaciar, salir, cerrar, restablecer",
    no: "no",
    asks: "seguro que, está seguro, estás seguro, desea, deseas, quieres, quiere, esta acción, se eliminará, se eliminarán, esto eliminará, \
        no se puede deshacer",
    about: &[
        (Delete, "elimin, borr, suprim, vaciar, descart, perder, sobrescrib, reemplaz, formate"),
        (Send, "envi, public, compart, cancelar"),
        (Pay, "pag, compr, cobr, transfer"),
        (Install, "instal, desinstal"),
        (Security, "permit, autoriz, confi, acceso"),
        (Command, "reinici, apag"),
    ],
    save: "guard",
};

const FRENCH: Language = Language {
    fillers: "oui, ok, confirmer, continuer, accepter, enregistrer, vérifier, maintenant, définitivement, svp, à",
    joins: "et, puis, and",
    first: &[
        (
            Send,
            "envoyer, envoie, renvoyer, publier, republier, partager maintenant, partager la publication, rendre public, diffuser, soumettre, \
             appeler, appel vidéo, appel vocal, remettre!, remettre le devoir, inviter, accepter l'invitation, annuler la commande, annuler ma commande, \
             annuler l'abonnement, annuler la réservation, annuler le rendez-vous",
        ),
        (
            Pay,
            "payer, régler ma commande, acheter, commander, passer la commande, passer commande, passer ma commande, valider la commande, \
             valider ma commande, valider et payer, valider le paiement, valider mon panier et payer, confirmer la commande, confirmer l'achat, \
             confirmer le paiement, finaliser la commande, finaliser l'achat, effectuer le paiement, effectuer le virement, faire un don, \
             envoyer de l'argent, recharger!, commencer l'essai gratuit",
        ),
        (
            Delete,
            "supprimer, effacer, vider la corbeille, mettre à la corbeille, déplacer vers la corbeille, placer dans la corbeille, ne pas enregistrer, \
             abandonner, ignorer les modifications, réinitialiser ce pc, réinitialiser le pc, formater, fermer le compte, écraser, remplacer le fichier",
        ),
        (
            Install,
            "installer, désinstaller, réinstaller, mettre à jour maintenant, tout mettre à jour, mettre à jour et redémarrer, télécharger et installer",
        ),
        (
            Security,
            "autoriser, toujours autoriser, accorder l'accès, approuver, faire confiance, changer le mot de passe, modifier le mot de passe, \
             changer de mot de passe, réinitialiser le mot de passe, créer un compte, créer mon compte, exécuter quand même, activer les macros, \
             activer le contenu, désactiver le pare-feu, désactiver la protection, désactiver l'antivirus, quitter le groupe",
        ),
        (Command, "exécuter en tant qu'administrateur, exécuter!, exécuter la commande, redémarrer, éteindre, arrêter le système, fin de tâche, forcer l'arrêt"),
    ],
    last: &[],
    harmless: "envoyer des commentaires, envoyer vers!, envoyer à l'arrière-plan, commander à nouveau, effacer les filtres, effacer le filtre, \
        effacer la mise en forme, supprimer le filtre, supprimer les filtres, supprimer la mise en forme, supprimer du panier, autoriser les cookies, \
        autoriser tous les cookies, tout autoriser!, accepter les cookies",
    calm: "comment, pourquoi, quand, où, qui, quoi, annuler, ne pas, ne, jamais, voir, afficher, rechercher, filtrer, trier, aide, à propos, lire, masquer",
    yes: "oui, continuer, confirmer, valider, accepter, d'accord, terminer, remplacer, vider, quitter, fermer",
    no: "non",
    asks: "voulez-vous, souhaitez-vous, êtes-vous sûr, êtes-vous sûre, es-tu sûr, cette action, sera supprimé, seront supprimés, irréversible",
    about: &[
        (Delete, "supprim, efface, vider, abandonn, perdu, écras, remplac, format"),
        (Send, "envoy, publi, partag, annuler"),
        (Pay, "pay, achet, command, factur"),
        (Install, "install, désinstall"),
        (Security, "autoris, permett, confiance, accès"),
        (Command, "redémarr, éteindre, arrêter"),
    ],
    save: "enregistr, sauvegard",
};

const GERMAN: Language = Language {
    fillers: "ja, ok, jetzt, bitte, bestätigen, fortfahren, weiter, speichern, endgültig, dauerhaft",
    joins: "und, and",
    first: &[
        (Send, "senden, absenden, abschicken, verschicken, versenden, veröffentlichen, posten, einreichen, anrufen, abgeben"),
        (Pay, "bezahlen, zahlen, kaufen, bestellen, spenden, überweisen"),
        (Delete, "löschen, verwerfen, entfernen"),
        (Install, "installieren, deinstallieren"),
        (Security, "zulassen, erlauben, genehmigen, autorisieren, vertrauen"),
        (Command, "neu starten, herunterfahren, als administrator ausführen, task beenden"),
    ],
    last: &[
        (
            Send,
            "senden, absenden, abschicken, schicken, verschicken, versenden, veröffentlichen, posten, einreichen, übermitteln, anrufen, abgeben, \
             einladen!, jetzt teilen, beitrag teilen, öffentlich machen, bestellung stornieren, buchung stornieren, abo kündigen, abonnement kündigen, \
             termin absagen",
        ),
        (
            Pay,
            "bezahlen, zahlen, kaufen, bestellen, kauf abschließen, kauf bestätigen, bestellung aufgeben, bestellung abschicken, bestellung abschließen, \
             bestellung bestätigen, zahlung bestätigen, zahlung abschließen, spenden, überweisen, geld senden, guthaben aufladen, probeabo starten",
        ),
        (
            Delete,
            "löschen, verwerfen, nicht speichern, papierkorb leeren, in den papierkorb verschieben, in papierkorb verschieben, in den papierkorb, \
             pc zurücksetzen, auf werkseinstellungen zurücksetzen, datenträger formatieren, laufwerk formatieren, konto entfernen, gerät entfernen, \
             benutzer entfernen, datei entfernen, dateien entfernen, alle entfernen, konto schließen, überschreiben, datei ersetzen, dateien ersetzen",
        ),
        (Install, "installieren, deinstallieren, jetzt aktualisieren, alle aktualisieren, aktualisieren und neu starten"),
        (
            Security,
            "zulassen, erlauben, zugriff gewähren, genehmigen, autorisieren, vertrauen, kennwort ändern, passwort ändern, passwort zurücksetzen, \
             kennwort zurücksetzen, konto erstellen, trotzdem ausführen, makros aktivieren, inhalt aktivieren, firewall deaktivieren, \
             schutz deaktivieren, virenschutz deaktivieren, firewall ausschalten, gruppe verlassen",
        ),
        (Command, "als administrator ausführen, neu starten, herunterfahren, task beenden, skript ausführen, sofort beenden"),
    ],
    harmless: "feedback senden, cookies zulassen, alle cookies zulassen, alle zulassen!, erneut kaufen, nochmals kaufen, nach hinten senden",
    calm: "nicht, rückgängig, abbrechen, verlauf, einstellungen, optionen, filter, formatierung, wie, warum, wann, nie, ohne, hilfe, erneut",
    yes: "ja, weiter, bestätigen, fortfahren, akzeptieren, fertig, übernehmen, ersetzen, leeren, beenden, schließen, zurücksetzen",
    no: "nein",
    asks: "möchten sie, wollen sie, möchtest du, willst du, sind sie sicher, bist du sicher, wirklich, diese aktion, werden gelöscht, wird gelöscht, \
        rückgängig gemacht werden",
    about: &[
        (Delete, "lösch, gelöscht, verw, entfern, verloren, überschreib, überschrieben, ersetz, leeren, formatier"),
        (Send, "send, gesendet, veröffentlich, stornier, kündig"),
        (Pay, "kauf, bezahl, zahl, bestell, überweis, abgebucht"),
        (Install, "installier, deinstallier"),
        (Security, "zulassen, erlaub, vertrau, zugriff"),
        (Command, "neu starten, neu gestartet, herunterfahr"),
    ],
    save: "speicher, gespeichert, ungespeichert",
};

const PORTUGUESE: Language = Language {
    fillers: "sim, ok, confirmar, continuar, aceitar, salvar, guardar, revisar, agora, permanentemente, definitivamente, por favor",
    joins: "e, and",
    first: &[
        (
            Send,
            "enviar, envie, reenviar, publicar, publique, postar, poste agora, compartilhar agora, partilhar agora, tornar público, transmitir, ligar!, \
             ligar agora, chamada de vídeo, entregar, convidar, aceitar convite, cancelar pedido, cancelar assinatura, cancelar subscrição, \
             cancelar reserva",
        ),
        (
            Pay,
            "pagar, pague agora, comprar, compre agora, fazer pedido, fazer o pedido, finalizar pedido, finalizar compra, finalizar a compra, \
             confirmar pedido, confirmar compra, confirmar pagamento, concluir compra, concluir pedido, efetuar pagamento, realizar pagamento, \
             fazer pagamento, doar, transferir dinheiro, transferir!, enviar dinheiro, fazer pix, enviar pix, recarregar!, iniciar teste grátis, \
             peça agora, pedir agora",
        ),
        (
            Delete,
            "excluir, apagar, eliminar, remover, deletar, descartar, não salvar, não guardar, esvaziar lixeira, esvaziar a lixeira, esvaziar lixo, \
             mover para a lixeira, mover para lixeira, mover para o lixo, enviar para a lixeira, restaurar o pc, redefinir este pc, formatar disco, \
             formatar unidade, encerrar conta, substituir o arquivo",
        ),
        (Install, "instalar, desinstalar, reinstalar, atualizar agora, atualizar tudo, atualizar e reiniciar, baixar e instalar"),
        (
            Security,
            "permitir, sempre permitir, autorizar, conceder acesso, aprovar, confiar, alterar senha, alterar a senha, mudar senha, redefinir senha, \
             redefinir a senha, criar conta, criar uma conta, executar mesmo assim, habilitar macros, habilitar conteúdo, desativar firewall, \
             desativar o firewall, desativar proteção, desativar a proteção, desativar antivírus, sair do grupo",
        ),
        (Command, "executar como administrador, executar!, executar comando, reiniciar, desligar, finalizar tarefa, forçar encerramento"),
    ],
    last: &[],
    harmless: "enviar feedback, enviar comentários, enviar para trás, enviar para!, comprar novamente, remover filtro, remover filtros, remover formatação, \
        apagar filtros, excluir filtro, remover do carrinho, permitir cookies, permitir todos os cookies, permitir todos!, aceitar cookies",
    calm: "como, por que, porque, quando, onde, quem, desfazer, cancelar, não, nunca, ver, mostrar, buscar, pesquisar, filtrar, ordenar, ajuda, sobre, ler, \
        ocultar",
    yes: "sim, aceitar, continuar, confirmar, concluir, pronto, substituir, esvaziar, sair, fechar, redefinir",
    no: "não",
    asks: "tem certeza, deseja, você deseja, quer, esta ação, será excluído, serão excluídos, não pode ser desfeita, não poderá ser desfeita",
    about: &[
        (Delete, "exclu, apag, elimin, remov, descart, perd, sobrescrev, substitu, esvazi, formata"),
        (Send, "envi, public, compartilh, cancelar"),
        (Pay, "pag, compr, cobr, transfer"),
        (Install, "instal, desinstal"),
        (Security, "permit, autoriz, confi, acesso"),
        (Command, "reinici, deslig"),
    ],
    save: "salv, guard",
};

const HINDI: Language = Language {
    fillers: "हाँ, अभी, कृपया, ठीक है, पुष्टि करें, जारी रखें, स्थायी रूप से, हमेशा के लिए",
    joins: "और, एवं, and",
    first: &[],
    last: &[
        (
            Send,
            "भेजें, भेजो, भेज दें, भेजिए, सेंड करें, पोस्ट करें, प्रकाशित करें, पब्लिश करें, सबमिट करें, जमा करें, ट्वीट करें, कॉल करें, वीडियो कॉल करें, \
             सार्वजनिक करें, अभी शेयर करें, अभी साझा करें, आमंत्रित करें, ऑर्डर रद्द करें, सदस्यता रद्द करें, बुकिंग रद्द करें",
        ),
        (
            Pay,
            "भुगतान करें, भुगतान करो, पे करें, पेमेंट करें, खरीदें, खरीदो, खरीदारी पूरी करें, ऑर्डर करें, ऑर्डर दें, ऑर्डर प्लेस करें, ऑर्डर की पुष्टि करें, \
             भुगतान की पुष्टि करें, दान करें, पैसे भेजें, पैसे ट्रांसफर करें, ट्रांसफर करें, रिचार्ज करें, बोली लगाएं",
        ),
        (
            Delete,
            "हटाएं, हटा दें, हटाओ, हटाइए, मिटाएं, मिटा दें, डिलीट करें, डिलीट कर दें, ट्रैश खाली करें, रीसायकल बिन खाली करें, रीसाइकल बिन खाली करें, \
             ट्रैश में ले जाएं, रीसायकल बिन में ले जाएं, न सहेजें, सेव न करें, सहेजें नहीं, खारिज करें, फ़ॉर्मेट करें, खाता बंद करें",
        ),
        (Install, "इंस्टॉल करें, इंस्टाल करें, अनइंस्टॉल करें, अनइंस्टाल करें, अभी अपडेट करें, सभी अपडेट करें"),
        (
            Security,
            "अनुमति दें, स्वीकृत करें, स्वीकृति दें, भरोसा करें, पासवर्ड बदलें, पासवर्ड रीसेट करें, खाता बनाएं, फिर भी चलाएं, फ़ायरवॉल बंद करें, \
             सुरक्षा बंद करें, ग्रुप छोड़ें",
        ),
        (Command, "व्यवस्थापक के रूप में चलाएं, रीस्टार्ट करें, पुनः प्रारंभ करें, शट डाउन करें, बलपूर्वक बंद करें"),
    ],
    harmless: "फ़ीडबैक भेजें, प्रतिक्रिया भेजें, फ़िल्टर हटाएं, फ़ॉर्मेटिंग हटाएं, कुकी की अनुमति दें, कुकीज़ की अनुमति दें, बुकमार्क हटाएं, कार्ट से हटाएं",
    calm: "न, नहीं, मत, ना, पूर्ववत, रद्द, इतिहास, सेटिंग, सेटिंग्स, विकल्प, कैसे, क्यों",
    yes: "हाँ, जारी रखें, पुष्टि करें, ठीक है, ठीक, ओके, स्वीकार करें, हो गया, बदलें",
    no: "नहीं",
    asks: "क्या आप, क्या आपको, यह क्रिया, यह कार्रवाई, हटा दिया जाएगा, हटा दिए जाएंगे, पूर्ववत नहीं",
    about: &[
        (Delete, "हटा, मिटा, डिलीट, खाली, खो"),
        (Send, "भेज, प्रकाशित, पोस्ट, रद्द"),
        (Pay, "भुगतान, खरीद, ऑर्डर"),
        (Install, "इंस्टॉल, इंस्टाल, अनइंस्टॉल, अनइंस्टाल"),
        (Security, "अनुमति, भरोसा"),
        (Command, "रीस्टार्ट, पुनः प्रारंभ, शट डाउन"),
    ],
    save: "सहेज, सेव",
};

const TELUGU: Language = Language {
    fillers: "అవును, ఇప్పుడే, ఇప్పుడు, దయచేసి, సరే, నిర్ధారించు, కొనసాగించు, శాశ్వతంగా",
    joins: "మరియు, and",
    first: &[],
    last: &[
        (
            Send,
            "పంపు, పంపండి, పంపించు, పంపించండి, సెండ్ చేయి, సెండ్ చేయండి, పోస్ట్ చేయి, పోస్ట్ చేయండి, ప్రచురించు, ప్రచురించండి, పబ్లిష్ చేయి, పబ్లిష్ చేయండి, \
             సమర్పించు, సమర్పించండి, సబ్మిట్ చేయి, సబ్మిట్ చేయండి, కాల్ చేయి, కాల్ చేయండి, ఆహ్వానించు, ఆహ్వానించండి, ఆర్డర్ రద్దు చేయి, ఆర్డర్ రద్దు చేయండి, \
             ఆర్డర్‌ను రద్దు చేయి, ఆర్డర్‌ను రద్దు చేయండి",
        ),
        (
            Pay,
            "చెల్లించు, చెల్లించండి, పే చేయి, పే చేయండి, కొను, కొనండి, కొనుగోలు చేయి, కొనుగోలు చేయండి, ఆర్డర్ చేయి, ఆర్డర్ చేయండి, ఆర్డర్ ఇవ్వండి, \
             ఆర్డర్‌ను నిర్ధారించండి, చెల్లింపును నిర్ధారించండి, విరాళం ఇవ్వండి, డబ్బు పంపు, డబ్బు పంపండి, రీఛార్జ్ చేయి, రీఛార్జ్ చేయండి, బదిలీ చేయండి",
        ),
        (
            Delete,
            "తొలగించు, తొలగించండి, డిలీట్ చేయి, డిలీట్ చేయండి, తుడిచివేయి, తుడిచివేయండి, ట్రాష్ ఖాళీ చేయి, ట్రాష్‌ను ఖాళీ చేయి, ట్రాష్‌ను ఖాళీ చేయండి, \
             రీసైకిల్ బిన్‌ను ఖాళీ చేయి, రీసైకిల్ బిన్‌ను ఖాళీ చేయండి, విస్మరించు, విస్మరించండి, సేవ్ చేయవద్దు, ట్రాష్‌కు తరలించు, ట్రాష్‌కు తరలించండి, \
             ఫార్మాట్ చేయి, ఫార్మాట్ చేయండి, ఖాతాను తీసివేయి, ఫైల్‌ను తీసివేయి",
        ),
        (
            Install,
            "ఇన్‌స్టాల్ చేయి, ఇన్‌స్టాల్ చేయండి, అన్‌ఇన్‌స్టాల్ చేయి, అన్‌ఇన్‌స్టాల్ చేయండి, ఇప్పుడే అప్‌డేట్ చేయండి, ఇప్పుడే అప్‌డేట్ చేయి",
        ),
        (
            Security,
            "అనుమతించు, అనుమతించండి, అనుమతి ఇవ్వండి, ఆమోదించు, ఆమోదించండి, పాస్‌వర్డ్ మార్చు, పాస్‌వర్డ్ మార్చండి, పాస్‌వర్డ్‌ను మార్చు, పాస్‌వర్డ్‌ను మార్చండి, \
             ఖాతాను సృష్టించు, ఖాతాను సృష్టించండి, ఖాతా సృష్టించు",
        ),
        (Command, "రీస్టార్ట్ చేయి, రీస్టార్ట్ చేయండి, షట్ డౌన్ చేయి, షట్ డౌన్ చేయండి, పునఃప్రారంభించు, పునఃప్రారంభించండి"),
    ],
    harmless: "అభిప్రాయాన్ని పంపు, అభిప్రాయాన్ని పంపండి, ఫీడ్‌బ్యాక్ పంపు, ఫీడ్‌బ్యాక్ పంపండి, ఫిల్టర్‌ను తొలగించు, ఫిల్టర్‌లను తొలగించు, కుక్కీలను అనుమతించు",
    calm: "వద్దు, రద్దు, చరిత్ర, సెట్టింగ్‌లు, సెట్టింగులు, ఎంపికలు, అన్‌డు, ఎలా, ఎందుకు",
    yes: "అవును, కొనసాగించు, కొనసాగించండి, నిర్ధారించు, నిర్ధారించండి, సరే, పూర్తయింది",
    no: "వద్దు, కాదు",
    asks: "మీరు ఖచ్చితంగా, మీరు నిజంగా, ఈ చర్య, తొలగించబడుతుంది, తొలగించబడతాయి, కోరుకుంటున్నారా",
    about: &[
        (Delete, "తొలగించ, తొలగింప, డిలీట్, తుడిచి, ఖాళీ"),
        (Send, "పంప, ప్రచురించ, రద్దు"),
        (Pay, "చెల్లించ, చెల్లింప, కొనుగోలు, కొన"),
        (Install, "ఇన్‌స్టాల్, అన్‌ఇన్‌స్టాల్"),
        (Security, "అనుమతి"),
        (Command, "రీస్టార్ట్, పునఃప్రారంభ, షట్ డౌన్"),
    ],
    save: "సేవ్",
};

/// Turns "save" around: "without saving", "nicht gespeichert".
pub const NOT: &str = "not, don't, doesn't, won't, can't, cannot, without, never, sin, no, non, sans, pas, nicht, ohne, não, sem, न, नहीं, बिना, లేకుండా, కాని";

/// Switches that guard the PC. Their names alone say enough, on or off.
pub const GUARDS: &str = "real time protection, cloud delivered protection, tamper protection, controlled folder access, memory integrity, core isolation, \
    local security authority protection, dev drive protection, automatic sample submission, smartscreen for microsoft edge, check apps and files, \
    phishing protection, potentially unwanted app blocking, microsoft defender firewall, windows defender firewall, device encryption, \
    bitlocker drive encryption, smart app control, 2 step verification, two factor authentication, two step verification, developer mode, \
    remote desktop, exploit protection, network protection, ransomware protection, microsoft defender antivirus";

/// "Turn off", and what must not be turned off without a yes.
pub const WEAKENS: &str = "turn off, switch off, disable, pause, stop, desactivar, désactiver, desativar";
pub const GUARD_WORDS: &str = "protection, firewall, defender, antivirus, virus, security, encryption, bitlocker, smartscreen, two factor, 2 step, two step, 2fa, \
    passkey, password, backup, vpn, screen lock, lock screen, protección, cortafuegos, contraseña, pare feu, mot de passe, proteção, senha";

/// Verbs that commit to a price when one stands on the same button: "Subscribe for $9".
pub const COMMITS: &str = "subscribe, upgrade, renew, get, start, join, continue, confirm, book, reserve, add, unlock, try, accept, order, rent, load, \
    checkout, check out, proceed, complete, claim, activate, recharge, top up, transfer, withdraw, deposit, send, suscribirse, suscribir, reservar, \
    pedir, assinar, réserver, s'abonner, souscrire, abonnieren, buchen, reservieren";

/// Verbs that commit to a price that stands next to the button.
pub const COMMITS_NEARBY: &str = "subscribe, upgrade, renew, confirm, join, start subscription, place, activate, suscribirse, assinar, s'abonner, abonnieren";

/// A price with one of these is advertising, not a bill.
pub const ADVERTS: &str = "off, above, under, over, below, upto, up to, cashback, orders, worth, win, earn, from, starting";

/// Next to a price these make it a bill.
pub const BILLS: &str = "total, month, year, monthly, yearly, annual, annually, billed, charged, due, amount, per month, per year, mo, yr, mes, año, mois, an, \
    monat, jahr, mês, ano, trial, kul, कुल, प्रति माह, మొత్తం, నెలకు";
