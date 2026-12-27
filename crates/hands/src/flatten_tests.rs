use glider_core::Can;

use super::*;

const WINDOW: Area = Area::new(0, 0, 1000, 800);

/// A node with everything inside it, easier to write down than indexes.
struct Part {
    node: Node,
    parts: Vec<Part>,
}

impl Part {
    fn set(mut self, change: impl FnOnce(&mut Node)) -> Part {
        change(&mut self.node);
        self
    }
    fn press(self) -> Part {
        self.set(|n| n.can.press = true)
    }
    fn select(self) -> Part {
        self.set(|n| n.can.select = true)
    }
    fn web(mut self) -> Part {
        self.node.maker = Maker::Web;
        self.parts = self.parts.into_iter().map(Part::web).collect();
        self
    }
}

fn part(kind: Kind, name: &str, area: (i32, i32, i32, i32), parts: Vec<Part>) -> Part {
    let area = Area::new(area.0, area.1, area.2, area.3);
    let can = Can { fill: kind == Kind::Edit, ..Can::default() };
    Part { node: Node { kind, name: name.into(), area, can, enabled: true, ..Node::default() }, parts }
}

fn leaf(kind: Kind, name: &str, area: (i32, i32, i32, i32)) -> Part {
    part(kind, name, area, vec![])
}

fn nodes(parts: Vec<Part>) -> Vec<Node> {
    fn add(p: Part, parent: Option<usize>, out: &mut Vec<Node>) {
        let me = out.len();
        out.push(Node { parent, ..p.node });
        for child in p.parts {
            add(child, Some(me), out);
        }
        out[me].end = out.len();
    }
    let mut out = Vec::new();
    for p in parts {
        add(p, None, &mut out);
    }
    out
}

fn window(parts: Vec<Part>) -> Vec<Node> {
    nodes(vec![part(Kind::Group, "The window", (0, 0, 1000, 800), parts)])
}

fn wish<'a>() -> Wish<'a> {
    Wish { window: WINDOW, popups_end: 0, search: None, limit: USUAL_LIMIT, no_places: false }
}

fn shown(nodes: &[Node], wish: &Wish) -> Vec<String> {
    flatten(nodes, wish).lines.iter().map(|l| format!("{}{}", " ".repeat(l.item.depth.into()), l.item.line(None).replace("[0] ", ""))).collect()
}

fn list(nodes: &[Node]) -> Vec<String> {
    shown(nodes, &wish())
}

#[test]
fn icon_buttons_get_a_name_from_somewhere() {
    let w = window(vec![
        leaf(Kind::Button, "", (0, 0, 30, 30)).press().set(|n| n.help = "Bold (Ctrl+B)".into()),
        leaf(Kind::Button, "", (40, 0, 30, 30)).press().set(|n| n.code_name = "btnSaveAs".into()),
        part(Kind::Button, "", (80, 0, 90, 30), vec![leaf(Kind::Image, "", (82, 2, 20, 20)), leaf(Kind::Text, "Share", (110, 5, 50, 20))]).press(),
        leaf(Kind::Link, "", (180, 0, 60, 30)).press().set(|n| n.value = Some("https://www.example.com/pricing?ref=1".into())),
        leaf(Kind::Button, "", (250, 0, 30, 30)).press(),
    ]);
    assert_eq!(list(&w), ["button \"Bold (Ctrl+B)\"", "button \"save as\"", "button \"Share\"", "link \"example.com/pricing\"", "button \"\""]);
}

#[test]
fn a_label_moves_into_its_field() {
    let w = window(vec![
        leaf(Kind::Text, "Email: *", (10, 10, 60, 20)),
        leaf(Kind::Edit, "", (80, 8, 200, 24)).set(|n| n.value = Some("sam@".into())),
        leaf(Kind::Text, "Your message", (10, 50, 100, 20)),
        leaf(Kind::Edit, "", (10, 74, 400, 200)),
        leaf(Kind::Check, "", (10, 300, 16, 16)).set(|n| n.on = Some(true)),
        leaf(Kind::Text, "Send me a copy", (32, 298, 120, 20)),
        leaf(Kind::Text, "Phone", (10, 340, 60, 20)),
        leaf(Kind::Edit, "Phone", (80, 338, 200, 24)),
    ]);
    assert_eq!(list(&w), ["edit \"Email\" = \"sam@\"", "edit \"Your message\"", "checkbox \"Send me a copy\" on", "edit \"Phone\""]);
}

#[test]
fn a_label_the_program_used_as_a_name_is_not_said_twice() {
    // The list is taller than the row its label is in, so they do not stand together.
    let w = window(vec![
        leaf(Kind::Text, "Fruit:", (330, 216, 60, 20)),
        part(Kind::List, "Fruit:", (400, 212, 160, 90), vec![leaf(Kind::Item, "Apple", (400, 212, 160, 20)).select()]),
        leaf(Kind::Text, "Loudness:", (20, 250, 80, 20)),
        leaf(Kind::Slider, "Volume", (110, 246, 200, 30)),
    ]);
    assert_eq!(list(&w), ["text \"Loudness:\"", "slider \"Volume\"", "list \"Fruit\"", " item \"Apple\""]);
}

#[test]
fn a_list_row_is_one_line_with_its_buttons_under_it() {
    let row = |y: i32, name: &str, size: &str| {
        part(
            Kind::Item,
            name,
            (0, y, 600, 30),
            vec![
                leaf(Kind::Text, name, (0, y, 100, 30)),
                leaf(Kind::Edit, "Size", (200, y, 100, 30)).set(|n| {
                    n.can.fill = false;
                    n.value = Some(size.into());
                }),
                leaf(Kind::Button, "Delete", (500, y, 60, 30)).press(),
            ],
        )
        .select()
    };
    let w = window(vec![part(Kind::List, "Files", (0, 0, 600, 100), vec![row(0, "notes.txt", "4 KB"), row(30, "plan.docx", "88 KB")])]);
    assert_eq!(
        list(&w),
        [
            "list \"Files\"",
            " item \"notes.txt\" = \"4 KB\"",
            "  button \"Delete\"",
            " item \"plan.docx\" = \"88 KB\"",
            "  button \"Delete\"",
        ]
    );
}

#[test]
fn rows_that_only_wrap_a_link_are_left_out() {
    let li = |y: i32, parts| part(Kind::Item, "", (0, y, 200, 20), parts);
    let w = window(vec![part(
        Kind::List,
        "",
        (0, 0, 200, 100),
        vec![
            li(0, vec![leaf(Kind::Link, "Home", (0, 0, 50, 20)).press()]).set(|n| n.name = "Home".into()),
            li(20, vec![leaf(Kind::Text, "Milk", (0, 20, 50, 20))]),
            li(40, vec![]),
        ],
    )
    .web()]);
    assert_eq!(list(&w), ["link \"Home\"", "item \"Milk\""]);
}

#[test]
fn text_a_browser_only_tells_as_the_name_of_its_row_is_not_lost() {
    let row = |y: i32, name: &str, parts: Vec<Part>| part(Kind::Item, name, (0, y, 600, 30), parts);
    let remove = |y: i32| leaf(Kind::Button, "Remove", (500, y, 80, 30)).press();
    let link = |y: i32, name: &str| leaf(Kind::Link, name, (0, y, 200, 30)).press();
    let files = part(
        Kind::List,
        "",
        (0, 0, 600, 200),
        vec![
            row(0, "Plan 2024.pdfRemove", vec![remove(0)]),
            row(30, "by Alice, 3 days ago Remove", vec![link(30, "Alice"), remove(30)]),
            row(60, "Home", vec![link(60, "Home")]),
            row(90, "HomeRemove", vec![link(90, "Home"), remove(90)]),
        ],
    );
    let cell = |x: i32, name: &str, parts: Vec<Part>| part(Kind::Cell, name, (x, 200, 300, 30), parts);
    let table = part(Kind::Row, "", (0, 200, 600, 30), vec![cell(0, "Invoice 7", vec![]), cell(300, "$45 Remove", vec![remove(200)])]);
    let w = window(vec![files.web(), table.web()]);
    assert_eq!(
        list(&w),
        [
            "item \"Plan 2024.pdf\"",
            " button \"Remove\"",
            "item \"by Alice, 3 days ago\"",
            " link \"Alice\"",
            " button \"Remove\"",
            "link \"Home\"",
            "link \"Home\"",
            "button \"Remove\"",
            "row \"Invoice 7, $45\"",
            " button \"Remove\"",
        ]
    );
}

#[test]
fn a_frame_that_only_repeats_the_window_title_is_left_out() {
    let w = nodes(vec![part(
        Kind::Group,
        "Orders - Profile 1 - Browser",
        (0, 0, 1000, 800),
        vec![
            part(Kind::Group, "Orders - Browser", (0, 0, 1000, 790), vec![leaf(Kind::Button, "Back", (0, 0, 50, 20)).press()]),
            part(Kind::Group, "Browser", (0, 0, 300, 100), vec![leaf(Kind::Button, "Next", (0, 30, 50, 20)).press()]),
        ],
    )]);
    assert_eq!(list(&w), ["button \"Back\"", "group \"Browser\"", " button \"Next\""]);
}

#[test]
fn a_table_row_is_one_line_with_its_controls_under_it() {
    let cell = |x: i32, name: &str, parts| part(Kind::Cell, name, (x, 0, 100, 20), parts);
    let w = window(vec![part(
        Kind::Table,
        "",
        (0, 0, 400, 100),
        vec![part(
            Kind::Row,
            "",
            (0, 0, 400, 20),
            vec![
                cell(0, "Invoice 12", vec![leaf(Kind::Text, "Invoice 12", (0, 0, 100, 20))]),
                cell(100, "$45", vec![]),
                cell(200, "Open", vec![leaf(Kind::Button, "Open", (200, 0, 50, 20)).press()]),
            ],
        )],
    )
    .web()]);
    assert_eq!(list(&w), ["row \"Invoice 12, $45\"", " button \"Open\""]);
}

#[test]
fn what_is_scrolled_away_is_counted_but_can_be_searched() {
    let row = |n: i32| leaf(Kind::Item, &format!("Row {n}"), (0, n * 20, 300, 20)).select();
    let w = window(vec![part(Kind::List, "Rows", (0, 0, 300, 100), (0..50).map(row).collect())]);
    let flat = flatten(&w, &wish());
    assert_eq!((flat.lines.len(), flat.more), (6, 45));
    let search = Search::new("row 42");
    let found = flatten(&w, &Wish { search: Some(&search), ..wish() });
    assert_eq!(found.lines.len(), 1);
    assert_eq!(found.lines[0].item.name, "Row 42");
}

#[test]
fn what_a_list_does_not_even_tell_about_is_estimated() {
    let row = |n: i32| leaf(Kind::Item, &format!("Row {n}"), (0, n * 20, 300, 20)).select();
    let w = window(vec![
        part(Kind::List, "Rows", (0, 0, 300, 100), (0..5).map(row).collect()).set(|n| {
            n.can.scroll = true;
            n.shows = 0.003;
        }),
        leaf(Kind::Button, "Not in the list", (0, 200, 100, 20)).press(),
    ]);
    assert_eq!(flatten(&w, &wish()).more, 1700);
    assert_eq!([0.0, 7.4, 19.9, 25.0, 1587.3].map(round_off), [0, 7, 20, 25, 1600]);
}

#[test]
fn programs_that_call_everything_off_screen_are_not_believed() {
    let w = window(vec![leaf(Kind::Button, "Go", (0, 0, 90, 20)).press().set(|n| n.offscreen = true)]);
    assert_eq!(list(&w), ["button \"Go\""]);
}

#[test]
fn passwords_are_marked_and_never_carry_a_value() {
    let w = window(vec![leaf(Kind::Edit, "Password", (0, 0, 200, 20)).set(|n| {
        n.password = true;
        n.value = Some("hunter2".into());
    })]);
    let flat = flatten(&w, &wish());
    assert!(flat.lines[0].item.password);
    assert_eq!(flat.lines[0].item.value, None);
    let search = Search::new("hunter2");
    assert!(flatten(&w, &Wish { search: Some(&search), ..wish() }).lines.is_empty(), "a search must not reveal it either");
}

#[test]
fn a_long_page_is_cut_fairly_and_honestly() {
    let mut parts = vec![leaf(Kind::Edit, "Search", (0, 0, 100, 1000)).set(|n| n.focused = true)];
    parts.extend((0..400).map(|n| leaf(Kind::Link, &format!("Link {n}"), (n % 90, n, 50, 20)).press()));
    parts.extend((0..100).map(|n| leaf(Kind::Text, &format!("Text {n}"), (500, n * 7, 50, 20))));
    let w = window(parts);
    let flat = flatten(&w, &wish());
    assert_eq!((flat.lines.len(), flat.more), (150, 501 - 150));
    let count = |k: Kind| flat.lines.iter().filter(|l| l.item.kind == k).count();
    assert_eq!((count(Kind::Edit), count(Kind::Link), count(Kind::Text)), (1, 104, 45));
}

#[test]
fn old_windows_are_sorted_by_place_and_pages_are_not() {
    let parts = || {
        vec![
            leaf(Kind::Button, "OK", (100, 700, 80, 30)).press(),
            leaf(Kind::Edit, "Name", (100, 10, 80, 30)),
            leaf(Kind::Button, "Cancel", (10, 700, 80, 30)).press(),
        ]
    };
    assert_eq!(list(&window(parts())), ["edit \"Name\"", "button \"Cancel\"", "button \"OK\""]);
    let page = nodes(vec![part(Kind::Group, "", (0, 0, 1000, 800), parts()).web()]);
    assert_eq!(list(&page), ["button \"OK\"", "edit \"Name\"", "button \"Cancel\""]);
}

#[test]
fn a_closed_dropdown_keeps_its_options_to_itself() {
    let combo = |open| {
        let options = (0..200).map(|n| leaf(Kind::Item, &format!("Country {n}"), (0, 900 + n * 20, 100, 20)).select()).collect();
        window(vec![
            part(Kind::Combo, "Country", (0, 780, 100, 20), vec![leaf(Kind::Button, "Open", (80, 780, 20, 20)).press(), part(Kind::List, "Country", (0, 900, 100, 200), options)])
                .set(|n| {
                    n.open = Some(open);
                    n.value = Some("India".into());
                }),
        ])
    };
    let closed = flatten(&combo(false), &wish());
    assert_eq!((closed.lines.len(), closed.more), (1, 0));
    let open = flatten(&combo(true), &wish());
    assert_eq!(open.lines.len(), 11, "the list hangs out of the window but is on screen");
    assert_eq!(open.more, 190);
}

#[test]
fn thin_windows_ask_for_a_picture() {
    let game = window(vec![leaf(Kind::Group, "", (0, 0, 1000, 800))]);
    assert!(flatten(&game, &wish()).thin);
    let buttons = |n: i32| (0..n).map(|i| leaf(Kind::Button, &format!("Tool {i}"), (i * 40, 0, 40, 40)).press());
    let mut drawing: Vec<Part> = buttons(12).collect();
    drawing.push(leaf(Kind::Image, "Canvas", (0, 50, 1000, 700)));
    assert!(flatten(&window(drawing), &wish()).thin);
    assert!(!flatten(&window(buttons(12).collect()), &wish()).thin);
    let mut page: Vec<Part> = buttons(12).collect();
    page.push(part(Kind::Document, "Page", (0, 50, 1000, 700), vec![leaf(Kind::Text, "Hello", (0, 60, 50, 20))]).web());
    assert!(!flatten(&window(page), &wish()).thin);
}

#[test]
fn open_menus_come_first_and_survive_the_limit() {
    let mut all = nodes(vec![part(Kind::Menu, "Edit", (900, 700, 200, 60), vec![leaf(Kind::MenuItem, "Copy", (900, 700, 200, 30)).press(), leaf(Kind::MenuItem, "Paste", (900, 730, 200, 30)).press()])]);
    let popups_end = all.len();
    let main = window((0..300).map(|n| leaf(Kind::Button, &format!("B{n}"), (n, n, 20, 20)).press()).collect());
    all.extend(main.into_iter().map(|n| Node { end: n.end + popups_end, parent: n.parent.map(|p| p + popups_end), ..n }));
    let lines = shown(&all, &Wish { popups_end, limit: 10, ..wish() });
    assert_eq!(lines.len(), 10);
    assert_eq!(lines[..2], ["menuitem \"Copy\"", "menuitem \"Paste\""]);
}

#[test]
fn pieces_of_a_sentence_become_one_line() {
    let page = window(vec![part(
        Kind::Group,
        "",
        (0, 0, 900, 700),
        vec![
            leaf(Kind::Text, "Total:", (10, 10, 40, 20)),
            leaf(Kind::Text, "$45.00", (55, 10, 60, 20)),
            leaf(Kind::Link, "Pay", (120, 10, 40, 20)).press(),
            leaf(Kind::Text, "now", (165, 10, 40, 20)),
            leaf(Kind::Text, "Another line", (10, 40, 90, 20)),
        ],
    )
    .web()]);
    assert_eq!(list(&page), ["text \"Total: $45.00\"", "link \"Pay\"", "text \"now\"", "text \"Another line\""]);
}

#[test]
fn a_heading_is_said_once() {
    let heading = |y: i32, name: &str, parts| part(Kind::Heading, name, (0, y, 400, 30), parts);
    let page = window(vec![part(
        Kind::Group,
        "",
        (0, 0, 900, 700),
        vec![
            heading(0, "Chapter 1: Start", vec![leaf(Kind::Text, "Chapter 1:", (0, 0, 80, 30)), leaf(Kind::Text, "Start", (200, 0, 80, 30))]),
            heading(40, "Read more", vec![leaf(Kind::Link, "Read more", (0, 40, 80, 30)).press()]),
            // The title of the page stays, although a link to it stands right below.
            heading(80, "Orders", vec![leaf(Kind::Text, "Orders", (0, 80, 80, 30))]),
            leaf(Kind::Link, "Orders", (0, 120, 80, 30)).press(),
        ],
    )
    .web()]);
    assert_eq!(list(&page), ["heading \"Chapter 1: Start\"", "link \"Read more\"", "heading \"Orders\"", "link \"Orders\""]);
}

#[test]
fn frames_need_something_inside_and_give_depth() {
    let w = window(vec![
        part(Kind::Group, "Billing address", (0, 0, 500, 100), vec![leaf(Kind::Edit, "Street", (0, 10, 100, 20))]),
        part(Kind::Group, "Empty", (0, 100, 500, 100), vec![leaf(Kind::Text, "•", (0, 110, 10, 10))]),
        part(Kind::Group, "Save", (0, 200, 500, 100), vec![leaf(Kind::Button, "Save", (0, 210, 100, 20)).press()]),
        leaf(Kind::Text, "Only for screen readers", (0, 300, 1, 1)),
    ]);
    assert_eq!(list(&w), ["group \"Billing address\"", " edit \"Street\"", "button \"Save\""]);
}

#[test]
fn a_tab_does_not_swallow_the_page_it_shows() {
    let w = window(vec![
        part(
            Kind::Tab,
            "General",
            (0, 0, 80, 24),
            vec![
                leaf(Kind::Button, "Close", (60, 2, 16, 16)).press(),
                leaf(Kind::Text, "Font size", (10, 100, 80, 20)),
                leaf(Kind::Button, "Apply", (10, 200, 80, 20)).press(),
            ],
        )
        .select(),
    ]);
    assert_eq!(list(&w), ["tab \"General\"", " text \"Font size\"", " button \"Apply\""]);
}

#[test]
fn clickable_boxes_are_buttons_but_clickable_pages_are_not() {
    let card = part(Kind::Group, "", (0, 0, 200, 100), vec![leaf(Kind::Text, "Pro plan", (10, 10, 80, 20)), leaf(Kind::Text, "$20", (10, 40, 80, 20))]).press();
    let body = part(Kind::Group, "", (0, 0, 1000, 800), vec![card, leaf(Kind::Link, "A", (0, 200, 9, 9)).press(), leaf(Kind::Link, "B", (0, 220, 9, 9)).press(), leaf(Kind::Link, "C", (0, 240, 9, 9)).press(), leaf(Kind::Link, "D", (0, 260, 9, 9)).press(), leaf(Kind::Link, "E", (0, 280, 9, 9)).press()]).press();
    assert_eq!(list(&window(vec![body.web()])), ["button \"Pro plan $20\"", "link \"A\"", "link \"B\"", "link \"C\"", "link \"D\"", "link \"E\""]);
}

#[test]
fn a_minimized_window_still_lists_its_controls() {
    let w = window(vec![leaf(Kind::Button, "Play", (-32000, -32000, 10, 10)).press().set(|n| n.offscreen = true)]);
    assert!(list(&w).is_empty());
    let flat = flatten(&w, &Wish { no_places: true, ..wish() });
    assert_eq!((flat.lines.len(), flat.thin), (1, false));
}

#[test]
fn empty_spreadsheet_cells_make_room_for_full_ones() {
    let cell = |n: i32, value: Option<&str>| {
        leaf(Kind::Row, &format!("B{n}"), (0, n * 2, 50, 20)).select().set(|c| {
            c.can.fill = true;
            c.value = value.map(str::to_owned);
        })
    };
    let w = window((0..300).map(|n| cell(n, (n % 10 == 0).then_some("42"))).collect());
    let flat = flatten(&w, &Wish { limit: 40, ..wish() });
    assert_eq!(flat.lines.iter().filter(|l| l.item.value.is_some()).count(), 30);
    assert_eq!(flat.more, 260);
}

#[test]
fn positions_left_of_the_main_screen_work_the_same() {
    let mut w = window(vec![leaf(Kind::Button, "Go", (10, 10, 50, 20)).press(), leaf(Kind::Button, "Half", (980, 10, 50, 20)).press()]);
    for n in &mut w {
        n.area.x -= 1920;
    }
    let flat = flatten(&w, &Wish { window: Area::new(-1920, 0, 1000, 800), ..wish() });
    assert_eq!(flat.lines[0].item.area, Area::new(-1910, 10, 50, 20));
    assert_eq!(flat.lines[1].item.area, Area::new(-940, 10, 20, 20), "only the part that shows");
}

/// Small repeatable random numbers, so a failure can be looked at again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: i32) -> i32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % below.max(1) as u64) as i32
    }
}

#[test]
fn any_window_at_all_gives_a_sane_list() {
    const KINDS: [Kind; 14] = [
        Kind::Button, Kind::Link, Kind::Edit, Kind::Text, Kind::Check, Kind::Combo, Kind::List, Kind::Item, Kind::Row, Kind::Cell,
        Kind::Tab, Kind::Image, Kind::Group, Kind::Document,
    ];
    fn grow(dice: &mut Dice, depth: i32) -> Part {
        let area = (dice.roll(1400) - 200, dice.roll(1100) - 200, dice.roll(600) - 5, dice.roll(400) - 5);
        let name = ["", "Save", "Total", "Name", "•", "Very long name with many words in it"][dice.roll(6) as usize];
        let inside = if depth == 0 { 0 } else { dice.roll(5) };
        let kind = KINDS[dice.roll(14) as usize];
        part(kind, name, area, (0..inside).map(|_| grow(dice, depth - 1)).collect()).set(|n| {
            n.can.press = dice.roll(2) == 0;
            n.can.scroll = dice.roll(5) == 0;
            n.offscreen = dice.roll(5) == 0;
            n.junk = dice.roll(30) == 0;
            n.open = [None, Some(true), Some(false)][dice.roll(3) as usize];
            n.maker = [Maker::Web, Maker::Classic][dice.roll(2) as usize];
        })
    }
    let search = Search::new("total");
    for seed in 0..400 {
        let mut dice = Dice(seed);
        let w = window((0..dice.roll(6)).map(|_| grow(&mut dice, 5)).collect());
        let limit = 1 + dice.roll(40) as usize;
        for search in [None, Some(&search)] {
            let flat = flatten(&w, &Wish { limit, search, ..wish() });
            assert!(flat.lines.len() <= limit, "seed {seed}");
            let mut seen: Vec<usize> = flat.lines.iter().map(|l| l.node).collect();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), flat.lines.len(), "seed {seed}: a control is listed twice");
            for l in &flat.lines {
                assert!(search.is_some() || WINDOW.intersect(l.item.area) == l.item.area || w.iter().any(|n| n.open == Some(true)), "seed {seed}");
                assert!(l.item.depth == 0 || flat.lines[0].item.depth == 0, "seed {seed}");
            }
        }
    }
}

#[test]
fn a_mail_and_its_box_are_one_line() {
    let mail = |y: i32, words: &str, on: bool| {
        let tick = |name: &str| leaf(Kind::Check, name, (0, y, 20, 20)).set(move |n| (n.on, n.can.toggle) = (Some(on), true));
        part(Kind::Row, words, (0, y, 600, 30), vec![tick(words), leaf(Kind::Check, "Not starred", (30, y, 20, 20)).set(|n| (n.on, n.can.toggle) = (Some(false), true))]).press()
    };
    let w = window(vec![part(Kind::Table, "", (0, 0, 600, 60), vec![mail(0, "Maya, Lunch", true), mail(30, "Bank, Statement", false)])]);
    let shown = list(&w);
    assert_eq!(shown.iter().filter(|l| l.contains("row ")).map(|l| l.trim()).collect::<Vec<_>>(), ["row \"Maya, Lunch\" on", "row \"Bank, Statement\" off"], "{shown:?}");
    assert_eq!(shown.iter().filter(|l| l.contains("Not starred")).count(), 2);
}
