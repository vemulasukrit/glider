//! A bare place in a picture, `@x,y`. Before Glider presses there it finds out what is there: from the
//! list of controls, else from what the model says it is pressing. Such words can only bring up a
//! question, never save one that the user has to answer.

use glider_core::{Area, Item, Kind, Point, Scene};

use crate::words::plain;

/// Words this close to a place belong to it: an icon beside its label, a press just off the edge.
const BESIDE: i32 = 12;
/// A box of at most this size is one thing. A larger one only holds others.
const ONE_THING: (i32, i32) = (320, 90);

/// What a press at an unknown place could do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// A drawing, a model, a game: presses are the work itself, and there is a way back.
    Canvas,
    /// Mail, chat, shop, bank, a form, a dialog: something may go out for good.
    Lasting,
    Plain,
}

/// The smallest control at this place that says something about itself.
pub fn under(scene: &Scene, at: Point) -> Option<&Item> {
    let there = scene.items.iter().filter(|i| i.area.contains(at) && speaks(i));
    there.min_by_key(|i| i64::from(i.area.w) * i64::from(i.area.h))
}

/// Something with words right beside this place.
pub fn beside(scene: &Scene, at: Point) -> Option<&Item> {
    let near = scene.items.iter().filter(|i| speaks(i) && !i.name.trim().is_empty()).map(|i| (gap(i.area, at), i));
    near.filter(|(gap, i)| *gap <= BESIDE && !i.area.is_empty()).min_by_key(|(gap, _)| *gap).map(|(_, i)| i)
}

fn gap(a: Area, at: Point) -> i32 {
    let across = (a.x - at.x).max(at.x - a.right()).max(0);
    let down = (a.y - at.y).max(at.y - a.bottom()).max(0);
    across.max(down)
}

/// A whole page or toolbar says nothing about one place in it.
fn speaks(item: &Item) -> bool {
    let is_small = item.area.w <= ONE_THING.0 && item.area.h <= ONE_THING.1;
    match item.kind {
        Kind::Edit | Kind::Combo | Kind::Slider | Kind::Spinner => true,
        Kind::Group | Kind::Document | Kind::Toolbar | Kind::List | Kind::Tree | Kind::Table | Kind::Menu | Kind::Image | Kind::Progress | Kind::Other => is_small && has_words(&item.name),
        _ => has_words(&item.name),
    }
}

/// Do these words, as `Hands::describe` gives them, say what the control is?
pub fn is_told(words: &str) -> bool {
    let (kind, rest) = words.lines().next().unwrap_or_default().split_once('"').unwrap_or_default();
    match kind.trim() {
        "edit" | "dropdown" | "slider" | "number" => true,
        // How large these are is not told, and a whole page has a name as well.
        "" | "control" | "group" | "document" | "toolbar" | "list" | "tree" | "table" | "menu" | "image" | "progress" | "pane" | "other" | "window" => false,
        _ => has_words(rest.rsplit_once('"').map_or(rest, |(name, _)| name)),
    }
}

/// "Send", but not "button", "here" or "?".
pub fn has_words(name: &str) -> bool {
    const EMPTY: [&str; 14] = ["button", "icon", "here", "this", "that", "it", "place", "a place", "control", "the button", "image", "unknown", "something", "spot"];
    let name = plain(name);
    name.chars().any(char::is_alphanumeric) && !EMPTY.contains(&name.as_str())
}

/// A large picture that the program draws itself: a board, a map, a sheet for drawing. Whichever program it is, presses
/// on it are the work itself.
fn is_surface(scene: &Scene, at: Point) -> bool {
    let there = scene.items.iter().filter(|i| i.area.contains(at)).min_by_key(|i| i64::from(i.area.w) * i64::from(i.area.h));
    there.is_some_and(|i| matches!(i.kind, Kind::Image | Kind::Other) && i.area.w > ONE_THING.0 && i.area.h > ONE_THING.1)
}

/// Where an unknown press happens. Judged by what is at the place, and by the program and the title of the window.
pub fn ground(scene: &Scene, at: Point) -> Ground {
    const LASTING_APPS: &[&str] = &[
        "outlook", "olk", "hxoutlook", "thunderbird", "mailbird", "mail", "em client", "mailclient", "whatsapp", "telegram", "discord", "slack", "teams", "ms-teams", "msteams", "signal",
        "messenger", "skype", "zoom", "wechat", "weixin", "line", "viber", "element", "beeper", "phonelink", "yourphone",
    ];
    const MONEY: &[&str] = &["checkout", "check out", "payment", "pay", "bank", "banking", "paypal", "upi", "cart", "basket", "your order", "billing", "transfer"];
    const LASTING_TITLES: &[&str] = &[
        "mail", "gmail", "inbox", "outlook", "compose", "new message", "message", "messages", "chat", "chats", "whatsapp", "telegram", "messenger", "discord", "slack", "teams", "shop", "store",
        "amazon", "flipkart", "ebay", "etsy", "order", "orders", "booking", "form", "forms", "survey", "application", "apply", "register", "sign up", "invoice", "post", "tweet", "linkedin",
        "instagram", "facebook", "reddit", "delete", "remove", "confirm", "confirmation", "are you sure", "warning", "dialog",
    ];
    let Some(window) = &scene.window else { return Ground::Plain };
    let title = format!(" {} ", plain(&window.title));
    let names = |words: &[&str]| words.iter().any(|w| title.contains(&format!(" {w} ")));
    let app = window.app.to_lowercase();
    // "Do you want to save the changes?" also comes from a drawing program.
    let answers = scene.items.iter().filter(|i| i.kind == Kind::Button && ["ok", "cancel", "yes", "no", "don't save"].contains(&plain(&i.name).as_str())).count();
    if names(MONEY) || answers >= 2 {
        return Ground::Lasting;
    }
    // Something to fill in, apart from the box for an address or a search.
    let fields = scene.items.iter().filter(|i| matches!(i.kind, Kind::Edit | Kind::Combo) && i.enabled).map(|i| plain(&i.name));
    let is_form = fields.filter(|n| !n.contains("search") && !n.contains("address and") && !n.contains("url")).count() >= 2;
    if LASTING_APPS.contains(&app.as_str()) || names(LASTING_TITLES) || is_form {
        Ground::Lasting
    } else if is_surface(scene, at) {
        Ground::Canvas
    } else {
        Ground::Plain
    }
}

#[cfg(test)]
mod tests {
    use glider_core::WindowInfo;

    use super::*;

    fn item(kind: Kind, name: &str, area: Area) -> Item {
        Item { kind, name: name.into(), area, enabled: true, ..Item::default() }
    }

    fn page(app: &str, title: &str, items: Vec<Item>) -> Scene {
        Scene { window: Some(WindowInfo { title: title.into(), app: app.into(), ..WindowInfo::default() }), items, ..Scene::default() }
    }

    #[test]
    fn the_smallest_thing_that_speaks_is_there() {
        let scene = page(
            "mail",
            "x",
            vec![
                item(Kind::Document, "New message", Area::new(0, 0, 1000, 700)),
                item(Kind::Button, "Send", Area::new(100, 100, 80, 30)),
                item(Kind::Button, "", Area::new(300, 100, 30, 30)),
                item(Kind::Group, "Attach", Area::new(500, 100, 60, 30)),
            ],
        );
        let name = |x, y| under(&scene, Point::new(x, y)).map(|i| i.name.as_str());
        assert_eq!((name(110, 110), name(310, 110), name(510, 110), name(700, 500)), (Some("Send"), None, Some("Attach"), None));
        assert_eq!(beside(&scene, Point::new(188, 110)).map(|i| i.name.as_str()), Some("Send"));
        assert!(beside(&scene, Point::new(230, 110)).is_none());
        assert!(is_told("button \"Send\"\nx") && is_told("edit \"\"") && !is_told("control \"\"\nInbox") && !is_told("document \"Inbox\"") && !is_told("button \"\"") && !is_told(""));
        assert!(has_words("Send") && !has_words("button") && !has_words(" ? "));
    }

    #[test]
    fn only_some_places_are_worth_a_question() {
        let ground = |scene: &Scene| super::ground(scene, Point::new(400, 300));
        for (app, title) in [
            ("outlook", "Untitled"), ("whatsapp", "WhatsApp"), ("chrome", "Checkout - Shop"), ("chrome", "Inbox (3) - Gmail"), ("chrome", "Net Banking"), ("thing", "Confirm"), ("chrome", "Canva - Payment"),
        ] {
            assert_eq!(ground(&page(app, title, Vec::new())), Ground::Lasting, "{app} {title}");
        }
        // Nobody has heard of these programs. What counts is the large picture under the press.
        let sheet = |kind| item(kind, "", Area::new(0, 0, 900, 600));
        for (app, title) in [("plonk", "zorble"), ("chrome", "Buoy desk")] {
            assert_eq!(ground(&page(app, title, vec![sheet(Kind::Image)])), Ground::Canvas, "{app} {title}");
            assert_eq!(ground(&page(app, title, vec![sheet(Kind::Document)])), Ground::Plain, "{app} {title}");
        }
        assert_eq!(ground(&page("chrome", "Inbox", vec![sheet(Kind::Image)])), Ground::Lasting);
        assert_eq!(ground(&page("vlc", "holiday.mp4", Vec::new())), Ground::Plain);
        let field = |name: &str| item(Kind::Edit, name, Area::default());
        assert_eq!(ground(&page("chrome", "Hello", vec![field("Name"), field("Street")])), Ground::Lasting);
        assert_eq!(ground(&page("chrome", "Hello", vec![field("Address and search bar"), field("Search")])), Ground::Plain);
        let button = |name: &str| item(Kind::Button, name, Area::default());
        assert_eq!(ground(&page("mspaint", "Paint", vec![button("Save"), button("Don't save"), button("Cancel")])), Ground::Lasting);
    }
}
