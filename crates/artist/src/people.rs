//! Faces and people in the scene language itself. A face needs true proportions, lids, lips
//! and folds, which no model should have to spell out: here one row becomes a small text with
//! all its shapes, changed by age, sex, origin, build and mood. Rows written below it work on
//! top of it. The body with its poses and clothes is in `bodies`.

use crate::bodies::{self, Arm, Pose, TALL, Upper};
use crate::made::{Sheet, hex};
use crate::math::{Dice, V3, linear, mix, v};
use crate::words::{AXIS, Args, INK, Key, Known, Row, args};

const PEOPLE: &Known = &[
    ("at", 3), ("turn", 1), ("tilt", 1), ("roll", 1), ("size", 1), ("high", 1), ("times", 1), ("step", 3), ("ring", 1), ("axis", AXIS), ("age", 1), ("smile", 1),
    ("gaze", 3), ("look", 3), ("nod", 1), ("seat", 1), ("skin", INK), ("hair", INK), ("eyes", INK), ("lips", INK), ("beard", INK), ("moustache", INK),
    // What they wear.
    ("coat", INK), ("jacket", INK), ("suit", INK), ("shirt", INK), ("blouse", INK), ("sweater", INK), ("jumper", INK), ("cardigan", INK), ("hoodie", INK), ("tshirt", INK), ("top", INK), ("dress", INK), ("uniform", INK),
    ("trousers", INK), ("pants", INK), ("jeans", INK), ("shorts", INK), ("skirt", INK), ("shoes", INK), ("boots", INK), ("sneakers", INK), ("sandals", INK), ("barefoot", 0),
    ("hat", INK), ("cap", INK), ("beanie", INK), ("headscarf", INK), ("scarf", INK), ("apron", INK), ("tie", INK), ("glasses", INK), ("backpack", INK),
    // What they hold.
    ("umbrella", INK), ("bag", INK), ("basket", INK), ("cup", INK), ("mug", INK), ("book", INK), ("newspaper", INK), ("phone", INK), ("flowers", INK), ("cane", INK), ("stick", INK), ("balloon", INK), ("box", INK),
    ("thin", 1), ("fat", 1), ("woman", 0), ("man", 0), ("girl", 0), ("boy", 0), ("child", 0), ("baby", 0), ("lady", 0), ("guy", 0),
    ("bald", 0), ("long", 0), ("short", 0), ("bun", 0), ("curly", 0), ("afro", 0), ("bob", 0), ("ponytail", 0), ("wavy", 0),
    ("african", 0), ("asian", 0), ("indian", 0), ("european", 0), ("latin", 0), ("arab", 0),
    ("walk", 0), ("walking", 0), ("sit", 0), ("sitting", 0), ("seated", 0), ("stand", 0), ("standing", 0), ("run", 0), ("running", 0), ("lean", 0), ("leaning", 0),
    ("wave", 0), ("waving", 0), ("hold", 0), ("holding", 0), ("read", 0), ("reading", 0), ("talk", 0), ("talking", 0), ("point", 0), ("pointing", 0), ("drink", 0), ("drinking", 0), ("carry", 0), ("carrying", 0),
    ("crossed", 0), ("arms", 0), ("hands", 0), ("pockets", 0), ("hips", 0), ("table", 0), ("lap", 0), ("listen", 0), ("listening", 0), ("looking", 0),
    ("open", 0), ("closed", 0), ("old", 0), ("young", 0), ("bust", 0),
];

/// The text of a face or a whole person, and the words of the row that place it.
pub fn build(r: &Row) -> (String, Args) {
    let mut a = args(&r.rest, PEOPLE);
    let whole = matches!(r.name.as_str(), "person" | "human");
    let one = Person::new(&a, r.no as u64, whole);
    let high = a.num("high").or(a.num("size")).unwrap_or(if whole { one.high } else { 1.0 }).abs().max(1e-3);
    a.keys.retain(|k| k.name != "size");
    a.keys.push(Key { name: "size", nums: vec![if whole { high / TALL } else { high }], ink: None, axis: None });
    let b = bodies::bones(&one);
    let mut s = Sheet::default();
    let (at, size, turn, tilt, roll) = b.head;
    if whole {
        bodies::dress(&one, &b, &mut s, false);
        bodies::things(&one, &b, &mut s, false);
        s.row(format!("group head at {:.4} {:.4} {:.4} turn {turn:.1} tilt {tilt:.1} roll {roll:.1} size {size:.4}", at.x, at.y, at.z));
        one.face(&mut s, false);
        s.row("end");
    } else {
        if one.dressed {
            // The body below the face, in the measure of the face.
            let k = 1.0 / size;
            s.row(format!("group at {:.4} {:.4} {:.4} size {k:.4}", -at.x * k, -at.y * k, -at.z * k));
            bodies::dress(&one, &b, &mut s, true);
            bodies::things(&one, &b, &mut s, true);
            s.row("end");
        }
        one.face(&mut s, true);
    }
    (s.0, a)
}

pub struct Person {
    /// The row it was written in: everybody is a little different.
    pub no: u64,
    /// 0 = up to 35 years, 1 = very old.
    old: f32,
    /// 1 = small child, 0 = grown up.
    pub child: f32,
    pub man: f32,
    smile: f32,
    /// Above 0 fat, below 0 thin.
    pub fat: f32,
    pub skin: V3,
    hair: V3,
    eyes: V3,
    lips: Option<V3>,
    cut: Cut,
    beard: Option<V3>,
    moustache: Option<V3>,
    origin: Origin,
    pub high: f32,
    pub near: bool,
    pub dressed: bool,
    pub upper: Upper,
    pub coat: V3,
    pub under: V3,
    pub short_sleeves: bool,
    pub trousers: V3,
    pub shorts: Option<V3>,
    pub legs: Option<V3>,
    pub skirt: Option<V3>,
    /// Where a skirt or dress ends: the share of the height of the hips.
    pub hem: f32,
    pub long_skirt: bool,
    pub shoes: V3,
    pub boots: bool,
    pub sneakers: bool,
    hat: Option<(Hat, V3)>,
    glasses: Option<V3>,
    pub scarf: Option<V3>,
    pub apron: Option<V3>,
    pub tie: Option<V3>,
    pub pack: Option<V3>,
    pub umbrella: Option<V3>,
    pub bag: Option<V3>,
    pub basket: Option<V3>,
    pub cup: Option<V3>,
    pub book: Option<V3>,
    pub phone: Option<V3>,
    pub flowers: Option<V3>,
    pub cane: Option<V3>,
    pub balloon: Option<V3>,
    pub crate_: Option<V3>,
    pub pose: Pose,
    pub arms: [Arm; 2],
    pub seat: Option<f32>,
    pub rest_y: f32,
    /// Extra lean forward, head turn and head tilt.
    pub bow: f32,
    pub look: f32,
    pub nod: f32,
    shut: bool,
    gaze: Option<V3>,
    /// Small differences from face to face, -1 to 1.
    own: [f32; 6],
}

#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Bald,
    Short,
    Long,
    Bob,
    Tail,
    Bun,
    Curly,
    Afro,
}

#[derive(Clone, Copy, PartialEq)]
enum Hat {
    Brim,
    Cap,
    Beanie,
    Cloth,
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    European,
    African,
    Asian,
    Indian,
    Latin,
}

impl Person {
    fn new(a: &Args, no: u64, whole: bool) -> Person {
        let has = |w: &str| a.has(w);
        let any = |w: &[&str]| w.iter().any(|w| a.has(w));
        let hexed = |r: f32, g: f32, b: f32| linear(v(r, g, b));
        let mut d = Dice::new(31, no);
        let small = any(&["child", "girl", "boy", "baby"]);
        let age = a.num("age").unwrap_or(if has("baby") { 2.0 } else if small { 7.0 } else if has("old") { 75.0 } else if has("young") { 22.0 } else { 34.0 }).clamp(1.0, 110.0);
        let woman = if any(&["woman", "girl", "lady", "dress", "skirt", "blouse"]) { true } else if any(&["man", "boy", "guy", "beard", "moustache", "suit", "tie"]) { false } else { whole && d.one() < 0.5 };
        let old = ((age - 35.0) / 48.0).clamp(0.0, 1.0);
        let child = ((15.0 - age) / 11.0).clamp(0.0, 1.0);
        let mut origin = if has("african") { Origin::African } else if has("asian") { Origin::Asian } else if has("indian") { Origin::Indian } else if any(&["latin", "arab"]) { Origin::Latin } else { Origin::European };
        let skin = a.key_ink("skin").or(a.inks.first().copied());
        if let Some(s) = skin
            && origin == Origin::European
        {
            // A dark skin without a word about the origin.
            origin = if s.grey() < 0.10 { Origin::African } else if s.grey() < 0.24 { Origin::Indian } else { origin };
        }
        let skin = skin.unwrap_or(match origin {
            Origin::African => hexed(0.45, 0.29, 0.21),
            Origin::Asian => hexed(0.87, 0.69, 0.55),
            Origin::Indian => hexed(0.66, 0.46, 0.33),
            Origin::Latin => hexed(0.76, 0.56, 0.43),
            Origin::European => hexed(0.87, 0.68, 0.58),
        });
        let grey = hexed(0.74, 0.72, 0.69);
        let usual = match origin {
            Origin::European => d.pick(&[hexed(0.36, 0.23, 0.14), hexed(0.24, 0.16, 0.11), hexed(0.50, 0.33, 0.18), hexed(0.66, 0.49, 0.29)]),
            _ => hexed(0.10, 0.075, 0.065),
        };
        let hair = a.key_ink("hair").unwrap_or(usual.mix(grey, ((old - 0.3) * 1.8).clamp(0.0, 1.0)));
        let wish = |w: &str| a.key(w).map(|k| k.ink.unwrap_or(hair));
        let cut = if has("bald") {
            Cut::Bald
        } else if has("afro") {
            Cut::Afro
        } else if has("bun") {
            Cut::Bun
        } else if has("curly") {
            Cut::Curly
        } else if has("ponytail") {
            Cut::Tail
        } else if has("bob") {
            Cut::Bob
        } else if any(&["long", "wavy"]) {
            Cut::Long
        } else if woman && !has("short") {
            if age > 62.0 { Cut::Bun } else if whole { d.pick(&[Cut::Long, Cut::Bob, Cut::Tail, Cut::Long]) } else { Cut::Long }
        } else {
            Cut::Short
        };

        // Clothes: what is written, otherwise something plain that differs from person to person.
        let cloth = |names: &[&str]| names.iter().find_map(|n| a.key(n).map(|k| k.ink));
        let calm = [hexed(0.27, 0.33, 0.42), hexed(0.46, 0.28, 0.22), hexed(0.34, 0.38, 0.29), hexed(0.55, 0.47, 0.36), hexed(0.30, 0.27, 0.30), hexed(0.60, 0.42, 0.22), hexed(0.38, 0.22, 0.26), hexed(0.42, 0.50, 0.55)];
        let light = [hexed(0.86, 0.82, 0.75), hexed(0.62, 0.70, 0.76), hexed(0.78, 0.56, 0.42), hexed(0.55, 0.62, 0.50), hexed(0.76, 0.66, 0.48), hexed(0.66, 0.34, 0.28)];
        let some = |d: &mut Dice, k: Option<V3>, list: &[V3]| {
            let own = d.pick(list);
            k.unwrap_or(own)
        };
        let mut dressed = true;
        let (upper, coat) = if let Some(c) = cloth(&["dress"]) {
            (Upper::Dress, some(&mut d, c, &light))
        } else if let Some(c) = cloth(&["coat", "uniform"]) {
            (Upper::Coat, some(&mut d, c, &calm))
        } else if let Some(c) = cloth(&["jacket", "suit", "cardigan"]) {
            (Upper::Jacket, some(&mut d, c, &calm))
        } else if let Some(c) = cloth(&["sweater", "jumper", "hoodie"]) {
            (Upper::Sweater, some(&mut d, c, &calm))
        } else if let Some(c) = cloth(&["shirt", "blouse"]) {
            (Upper::Shirt, some(&mut d, c, &light))
        } else if let Some(c) = cloth(&["tshirt", "top"]) {
            (Upper::Tee, some(&mut d, c, &light))
        } else {
            dressed = whole || has("bust");
            let u = if child > 0.3 { d.pick(&[Upper::Tee, Upper::Sweater, Upper::Jacket]) } else { d.pick(&[Upper::Shirt, Upper::Jacket, Upper::Sweater, Upper::Coat, Upper::Shirt]) };
            let c = if matches!(u, Upper::Shirt | Upper::Tee) { d.pick(&light) } else { d.pick(&calm) };
            (u, c)
        };
        // Two colours were given for coat and shirt: the shirt shows at the neck.
        let under = if matches!(upper, Upper::Coat | Upper::Jacket) { cloth(&["shirt", "blouse", "sweater", "tshirt"]).flatten() } else { None }.unwrap_or(d.pick(&[hexed(0.88, 0.86, 0.82), hexed(0.80, 0.78, 0.74), hexed(0.66, 0.72, 0.78)]));
        let suit = a.key_ink("suit");
        let dark = [hexed(0.19, 0.20, 0.24), hexed(0.25, 0.22, 0.20), hexed(0.24, 0.29, 0.38), hexed(0.42, 0.37, 0.30), hexed(0.17, 0.17, 0.18)];
        let trousers = cloth(&["trousers", "pants"]).flatten().or(suit).unwrap_or(d.pick(&dark));
        let trousers = a.key("jeans").map_or(trousers, |k| k.ink.unwrap_or(hexed(0.26, 0.34, 0.46)));
        let shorts = a.key("shorts").map(|k| k.ink.unwrap_or(d.pick(&calm)));
        let skirt = a.key("skirt").map(|k| k.ink.unwrap_or(d.pick(&calm)));
        let boots = has("boots");
        let sneakers = has("sneakers") || (child > 0.3 && !boots && !has("shoes"));
        let leather = [hexed(0.16, 0.12, 0.10), hexed(0.30, 0.19, 0.12), hexed(0.11, 0.10, 0.11)];
        let shoes = cloth(&["shoes", "boots", "sneakers", "sandals"]).flatten().unwrap_or(if has("barefoot") { skin } else if sneakers { d.pick(&[hexed(0.70, 0.20, 0.17), hexed(0.25, 0.36, 0.55), hexed(0.80, 0.78, 0.74)]) } else { d.pick(&leather) });
        let hat = [("hat", Hat::Brim, hexed(0.30, 0.24, 0.19)), ("cap", Hat::Cap, hexed(0.28, 0.30, 0.34)), ("beanie", Hat::Beanie, hexed(0.55, 0.25, 0.20)), ("headscarf", Hat::Cloth, hexed(0.40, 0.48, 0.58))]
            .into_iter()
            .find_map(|(w, h, c)| a.key(w).map(|k| (h, k.ink.unwrap_or(c))));
        let item = |names: &[&str], usual: V3| cloth(names).map(|c| c.unwrap_or(usual));
        let umbrella = item(&["umbrella"], hexed(0.15, 0.15, 0.18));
        let bag = item(&["bag"], hexed(0.45, 0.29, 0.18));
        let basket = item(&["basket"], hexed(0.66, 0.49, 0.29));
        let book = item(&["book", "newspaper"], hexed(0.48, 0.17, 0.14)).or((any(&["read", "reading"]) && !has("phone")).then(|| hexed(0.48, 0.17, 0.14)));
        let cup = item(&["cup", "mug"], hexed(0.90, 0.87, 0.81)).or(any(&["drink", "drinking"]).then(|| hexed(0.90, 0.87, 0.81)));
        let phone = item(&["phone"], hexed(0.08, 0.08, 0.09));
        let flowers = item(&["flowers"], hexed(0.86, 0.36, 0.34));
        let cane = item(&["cane", "stick"], hexed(0.38, 0.25, 0.15));
        let balloon = item(&["balloon"], hexed(0.84, 0.20, 0.16));
        let crate_ = item(&["box"], hexed(0.66, 0.51, 0.33));

        let pose = if any(&["run", "running"]) {
            Pose::Run
        } else if any(&["walk", "walking"]) {
            Pose::Walk
        } else if any(&["sit", "sitting", "seated"]) {
            Pose::Sit
        } else if any(&["lean", "leaning"]) {
            Pose::Lean
        } else {
            Pose::Stand
        };
        // The hand that has something to do; the other one rests.
        let busy = usize::from(d.one() < 0.62);
        let rest = 1 - busy;
        let usual = if pose == Pose::Sit { if has("table") { Arm::Rest } else { Arm::Lap } } else { Arm::Hang };
        let mut arms = [usual; 2];
        if pose == Pose::Stand && has("man") && d.one() < 0.3 {
            arms[rest] = Arm::Pocket;
        }
        if any(&["pockets"]) {
            arms = [Arm::Pocket; 2];
        }
        if any(&["crossed"]) || (any(&["arms"]) && !has("open")) {
            arms = [Arm::Cross; 2];
        }
        if any(&["hips"]) {
            arms = if has("hands") { [Arm::Hip; 2] } else { let mut a = arms; a[busy] = Arm::Hip; a };
        }
        if any(&["talk", "talking"]) {
            arms[busy] = Arm::Talk;
        }
        if any(&["point", "pointing"]) {
            arms[busy] = Arm::Point;
        }
        if any(&["wave", "waving"]) {
            arms[busy] = Arm::Wave;
        }
        let work = if book.is_some() || crate_.is_some() {
            arms = [Arm::Front; 2];
            None
        } else if any(&["drink", "drinking"]) {
            Some(Arm::Drink)
        } else if bag.is_some() || basket.is_some() {
            Some(Arm::Carry)
        } else if cane.is_some() {
            Some(Arm::Prop)
        } else if phone.is_some() {
            Some(if any(&["talk", "talking"]) { Arm::Ear } else { Arm::Hold })
        } else if umbrella.is_some() || cup.is_some() || flowers.is_some() || balloon.is_some() {
            Some(Arm::Hold)
        } else {
            None
        };
        if let Some(w) = work {
            // Who talks or waves and also holds something uses the other hand for it.
            let k = if matches!(arms[busy], Arm::Talk | Arm::Point | Arm::Wave) && w != Arm::Ear { rest } else { busy };
            arms[k] = w;
        }
        let bow = match pose {
            Pose::Sit if book.is_some() => 4.0,
            _ => 5.0 * old * if pose == Pose::Sit { 1.0 } else { 1.4 },
        } + 2.0 * child * d.one();

        // Where the head looks: a point in the scene, or degrees to a side.
        let place = a.v3("at").unwrap_or_default();
        let body = a.or("turn", 0.0);
        let mut nod = a.num("nod").unwrap_or(if book.is_some() { 26.0 } else if phone.is_some() && arms.contains(&Arm::Hold) { 22.0 } else { d.from(-2.0, 5.0) });
        let look = match a.key("look").map(|k| k.nums.clone()) {
            Some(n) if n.len() >= 3 => {
                let to = v(n[0], n[1], n[2]) - place;
                let high = if pose == Pose::Sit { 1.2 } else { 1.58 };
                nod = (high - to.y).atan2((to.x * to.x + to.z * to.z).sqrt()).to_degrees().clamp(-40.0, 45.0);
                let t = to.x.atan2(to.z).to_degrees() - body;
                ((t + 540.0).rem_euclid(360.0) - 180.0).clamp(-72.0, 72.0)
            }
            Some(n) if n.len() == 1 => n[0].clamp(-85.0, 85.0),
            _ if book.is_some() => d.off(4.0),
            _ if whole => d.off(if pose == Pose::Run { 5.0 } else { 16.0 }),
            _ => 0.0,
        };
        let man = if woman { 0.0 } else if has("man") || has("guy") || whole { 1.0 } else { 0.7 } * ((age - 9.0) / 10.0).clamp(0.0, 1.0);
        let grown = mix(1.66, 1.78, man) - 0.05 * old + d.off(0.035);
        let high = if age >= 17.0 { grown } else { 0.78 + (grown - 0.78) * ((age - 1.0) / 16.0).powf(0.85) };
        Person {
            no,
            old,
            child,
            man,
            smile: a.flag("smile", 0.6, if whole { 0.15 + 0.15 * d.one() } else { 0.10 }).clamp(-1.0, 1.0),
            fat: a.flag("fat", 0.6, 0.0).clamp(0.0, 1.0) - a.flag("thin", 0.6, 0.0).clamp(0.0, 1.0) + if whole { d.off(0.10) } else { 0.0 },
            skin,
            hair,
            eyes: a.key_ink("eyes").unwrap_or(if origin == Origin::European { d.pick(&[hexed(0.36, 0.25, 0.16), hexed(0.32, 0.42, 0.52), hexed(0.36, 0.40, 0.28)]) } else { hexed(0.20, 0.12, 0.08) }),
            lips: a.key_ink("lips"),
            cut,
            beard: wish("beard"),
            moustache: wish("moustache"),
            origin,
            high,
            near: !whole,
            dressed,
            upper,
            coat,
            under,
            short_sleeves: upper == Upper::Dress,
            trousers,
            shorts,
            legs: None,
            skirt: if upper == Upper::Dress { None } else { skirt },
            hem: if child > 0.3 { 0.62 } else if old > 0.5 { 0.40 } else { d.from(0.46, 0.60) },
            long_skirt: old > 0.5,
            shoes,
            boots,
            sneakers,
            hat,
            glasses: item(&["glasses"], hexed(0.10, 0.09, 0.09)),
            scarf: item(&["scarf"], hexed(0.62, 0.24, 0.18)),
            apron: item(&["apron"], hexed(0.84, 0.80, 0.72)),
            tie: item(&["tie"], hexed(0.36, 0.12, 0.13)),
            pack: item(&["backpack"], hexed(0.52, 0.24, 0.18)),
            umbrella,
            bag,
            basket,
            cup,
            book,
            phone,
            flowers,
            cane,
            balloon,
            crate_,
            pose,
            arms,
            seat: a.num("seat"),
            rest_y: 0.79,
            bow,
            look,
            nod,
            shut: has("closed"),
            gaze: a.v3("gaze"),
            own: std::array::from_fn(|_| d.off(1.0)),
        }
    }

    pub fn lower_is_skirt(&self) -> bool {
        self.skirt.is_some() || self.upper == Upper::Dress
    }

    /// The hand that holds the thing.
    pub fn holds(&self) -> Option<usize> {
        self.arms.iter().position(|a| matches!(a, Arm::Hold | Arm::Drink | Arm::Carry | Arm::Prop | Arm::Ear | Arm::Front))
    }

    /// A head of height 1: chin at -.5, eyes at 0, looking to +z. The skin comes last, so that
    /// tints and creases written below the face land on it.
    fn face(&self, s: &mut Sheet, near: bool) {
        let (old, kid, man, smile, fat) = (self.old, self.child, self.man, self.smile, self.fat);
        let mut add = |t: String| s.row(t);
        let [o0, o1, o2, o3, o4, _] = self.own;
        self.hair(&mut add, near);
        if let Some(c) = self.beard {
            add(format!("part beard hair {} {} long .10 fluff .3 curl .5", hex(c), hex(c * 0.5)));
            add("chain .300 -.10 .03 .024, .272 -.28 .09 .050, .150 -.43 .215 .070, 0 -.480 .275 .076 mirror".into());
            add("chain -.135 -.300 .315 .020, -.075 -.250 .372 .024, 0 -.248 .388 .014, .075 -.250 .372 .024, .135 -.300 .315 .020".into());
            add("comb 0 -1 .25\ntrim .45 above -.30 soft .05".into());
        } else if let Some(c) = self.moustache {
            add(format!("part moustache hair {} long .08 fluff .3", hex(c)));
            add("chain 0 -.248 .392 .016, .06 -.252 .380 .025, .145 -.290 .325 .010 mirror\ncomb .8 -.5 0 right 0\ncomb -.8 -.5 0 left 0".into());
        }
        // Eyebrows: old ones are thin and pale, those of men heavy.
        add(format!("part brows hair {} long {} fluff .1", hex(self.hair.mix(self.skin, 0.12) * mix(0.80, 1.0, old)), mix(0.040, 0.050, man)));
        let (thick, up) = (0.0085 + 0.0040 * man - 0.002 * kid - 0.002 * old, 0.100 + 0.010 * (1.0 - man) - 0.012 * old + 0.006 * o0);
        add(format!("chain .058 {} .348 {}, .118 {} .342 {thick}, .182 {} .302 {}, .232 {} .240 .003 mirror", up - 0.010, thick * 0.85, up + 0.010, up + 0.014, thick * 0.75, up - 0.010));
        add("comb 1 .15 -.3 right 0\ncomb -1 .15 -.3 left 0".into());

        let c = hex(self.skin);
        let deep = hex(self.skin * v(0.80, 0.62, 0.56));
        add(format!("part face skin {c} {deep}"));
        // The skull, the face below it, chin and jaw. Seen from the front a head is two thirds as wide as high.
        let (wide, chin) = (1.0 + 0.10 * fat + 0.04 * kid + 0.02 * o1, 0.050 * kid);
        let she = (1.0 - man) * (1.0 - kid);
        let broad = if self.origin == Origin::Asian { 0.010 } else { 0.0 };
        add(format!("egg 0 .110 -.062 {} .388 .418", 0.318 * wide));
        add(format!("egg 0 {} .080 {} {} .262 blend .14", -0.170 + chin * 0.4, (0.262 + 0.010 * man - 0.004 * she + broad) * wide, 0.300 - chin));
        add(format!("egg 0 {} .250 {} .062 .084 blend .08", -0.432 + chin, 0.074 + 0.022 * man + 0.010 * fat));
        let jaw = 0.236 + 0.022 * man + 0.035 * fat - 0.016 * she + 0.008 * o2;
        add(format!("chain .282 -.09 -.03 .045, {jaw} {} .040 .056, .112 {} .198 .058 blend .09 mirror", -0.285 + chin, -0.424 + chin));
        // Cheek bones, wide and high; below them the soft cheek.
        add(format!("egg {} {} .205 .088 .062 .080 blend .10 mirror", 0.172 + broad, -0.090 + 0.022 * smile));
        let full = 0.102 + 0.036 * fat.max(kid * 0.45) - 0.034 * old - 0.010 * man;
        add(format!("egg .160 {} .172 {full} {} {full} blend .10 mirror", -0.215 + 0.02 * kid + 0.01 * smile, full * 1.22));
        // Forehead, the ridge of the brow, and the hollows in which the eyes lie.
        let ridge = 0.028 + 0.004 * man;
        add(format!("chain -.210 .066 .232 {0}, -.120 .092 .298 {0}, 0 .074 .314 {0}, .120 .092 .298 {0}, .210 .066 .232 {0} blend {1}", ridge, 0.055 + 0.02 * kid));
        let hollow = 0.076 + 0.012 * old + 0.008 * man - 0.015 * kid - if self.origin == Origin::Asian { 0.014 } else { 0.0 };
        add(format!("cut egg .137 .002 .390 .086 .050 {hollow} blend .055 mirror"));
        if old > 0.3 || fat < -0.2 {
            add(format!("cut egg .240 -.215 .300 .070 .110 {} blend .09 mirror", 0.040 + 0.035 * old.max(-fat)));
            add("cut egg .305 .060 .235 .050 .070 .045 blend .06 mirror".into());
        }
        // The nose: bridge, tip, wings, nostrils, and the groove down to the lip.
        let nose = self.nose();
        let (out, long, wing) = (nose.x, nose.y, nose.z);
        let bridge = match self.origin {
            Origin::Asian | Origin::African => -0.020,
            Origin::Indian | Origin::Latin => 0.006,
            _ => 0.002 + 0.006 * o3,
        } - 0.008 * kid;
        add("cone 0 .02 .268 .050, 0 -.150 .325 .062 blend .07".into());
        add(format!("chain 0 .055 {} .022, 0 -.020 {} .024, 0 -.105 {} .029, 0 {} {} .034 blend .06", 0.318 + bridge, 0.342 + bridge + out * 0.5, 0.376 + bridge * 0.6 + out, -0.172 - long, 0.402 + out));
        add(format!("egg {} {} {} {wing} .023 .032 blend .022 mirror", 0.018 + wing * 0.90, -0.192 - long, 0.366 + out));
        add(format!("cut egg {} {} {} {} .0075 .015 turn 20 blend .008 mirror", 0.012 + wing * 0.40, -0.214 - long, 0.394 + out, wing * 0.42));
        // The front of the mouth is round, because the teeth stand in a bow.
        add(format!("egg 0 -.312 .262 .125 .088 {} blend .08", 0.098 - 0.014 * old));
        add("cut egg 0 -.252 .390 .010 .028 .020 blend .02".into());
        // Ears: a rim, a hollow, a lobe.
        add(format!("egg .326 -.060 -.050 .020 {} .054 roll -8 turn -14 blend .015 mirror", 0.090 + 0.018 * old - 0.01 * kid));
        add("cut egg .350 -.048 -.026 .014 .055 .030 blend .012 mirror".into());
        let throat = 0.180 + 0.045 * man + 0.03 * fat - 0.02 * kid;
        add(format!("cone 0 -.33 -.10 {throat}, 0 {} -.14 {} blend .10", if near { -0.86 } else { -0.70 }, throat + 0.020));
        add("chain .215 -.36 -.10 .030, .130 -.62 .005 .030, .045 -.80 .070 .024 blend .07 mirror".into());
        if near {
            // The muscles from behind the ears to the pit of the neck, the collar bones, the chest.
            add("chain .040 -.835 .080 .026, .17 -.81 .055 .026, .30 -.82 -.06 .026 blend .06 mirror".into());
            add("egg 0 -1.02 -.09 .46 .22 .19 blend .10".into());
        }
        if old > 0.4 {
            // Skin that has become too wide hangs along the jaw and under the chin.
            add(format!("egg .172 -.392 .185 .058 {} .058 blend .07 mirror", 0.052 * old));
            add("chain .040 -.46 .16 .020, .050 -.72 .02 .026 blend .09 mirror".into());
            add(format!("egg .134 -.074 .318 .058 {} .022 blend .025 mirror", 0.020 + 0.010 * old));
        }
        let _ = o4;
        self.eyes(&mut add);
        self.mouth(&mut add);
        self.colours(&mut add, near);
        // A small face shows its age by its forms, not by scratches.
        if old > 0.05 && near {
            self.wrinkles(&mut add);
        }
        if let Some(c) = self.glasses {
            let c = hex(c);
            add(format!("line {c} w .016 free .055 .035 .420, .135 .055 .405, .225 .035 .345, .228 -.045 .340, .140 -.080 .395, .058 -.045 .418, .055 .035 .420 mirror"));
            add(format!("line {c} w .016 free -.055 .015 .420, 0 .028 .430, .055 .015 .420"));
            add(format!("line {c} w .014 free .228 .020 .340, .320 .015 .150, .345 .0 -.05 mirror"));
        }
    }

    /// How far the nose stands out, how long it is, how wide its wings are.
    fn nose(&self) -> V3 {
        let she = (1.0 - self.man) * (1.0 - self.child);
        let [_, _, _, o3, o4, _] = self.own;
        let (flat, wide) = match self.origin {
            Origin::African => (-0.014, 0.009),
            Origin::Asian => (-0.014, 0.003),
            Origin::Indian => (0.002, 0.002),
            _ => (0.0, 0.0),
        };
        v(0.010 * self.man + 0.016 * self.old - 0.032 * self.child - 0.010 * she + flat + 0.006 * o3, 0.012 * self.old - 0.032 * self.child - 0.008 * she + 0.005 * o4, 0.0255 - 0.003 * she - 0.003 * self.child + wide)
    }

    fn eyes(&self, add: &mut impl FnMut(String)) {
        let gaze = self.gaze.map_or(String::new(), |g| format!("look {} {} {}", g.x, g.y, g.z));
        let asian = if self.origin == Origin::Asian { 0.10 } else { 0.0 };
        let lid = if self.shut { 1.0 } else { (0.17 + 0.16 * self.old + 0.10 * self.smile.max(0.0) - 0.08 * self.child + asian + if self.nod > 12.0 { 0.25 } else { 0.0 }).clamp(0.05, 0.62) };
        let r = 0.0605 + 0.010 * self.child + 0.0015 * (1.0 - self.man);
        add(format!("eye .137 -.002 {} {r} iris {} .50 face .12 0 1 lid {lid:.3} {gaze} mirror", 0.262 - 0.006 * self.old, hex(self.eyes)));
    }

    fn mouth(&self, add: &mut impl FnMut(String)) {
        let up = self.smile * 0.040;
        let she = (1.0 - self.man) * (1.0 - self.child);
        let wide = 0.112 + 0.022 * self.smile.max(0.0) - 0.014 * self.child + 0.004 * self.man;
        let thick = match self.origin {
            Origin::African => 0.012,
            Origin::Indian | Origin::Latin => 0.004,
            _ => 0.0,
        };
        let full = 0.034 + 0.006 * she + thick - 0.014 * self.old - 0.004 * self.child + 0.003 * self.own[5];
        let lips = hex(self.lips.unwrap_or(self.skin.mix(v(0.42, 0.07, 0.08), 0.46 + 0.08 * she - 0.20 * self.man - 0.10 * self.child) * mix(0.84, 0.78, self.old)));
        add(format!("mouth -{wide} {0} .325, -{1} {2} .372, 0 -.318 .390, {1} {2} .372, {wide} {0} .325 full {full} lips {lips}", -0.320 + up, wide * 0.5, -0.321 + up * 0.25));
        // The hollow under the lower lip.
        add("cut egg 0 -.386 .385 .058 .016 .030 blend .035".into());
        add(format!("crease {0} {1} .315, {2} {3} .305 w .010 power {4} mirror", wide * 0.98, -0.318 + up, wide * 1.14, -0.336 + up * 1.4, 0.55 - 0.35 * self.child));
    }

    fn colours(&self, add: &mut impl FnMut(String), near: bool) {
        let nose = self.nose();
        let (out, long, wing) = (nose.x, nose.y, nose.z);
        add(format!("tint {} near {} {} {} {} soft .003 mirror", hex(self.skin * v(0.12, 0.06, 0.06)), 0.012 + wing * 0.40, -0.212 - long, 0.390 + out, wing * 0.44));
        // Blood is close under the skin of cheeks, nose, ears and chin; around the eyes it is cooler and darker.
        let red = hex(self.skin * v(0.98, 0.62, 0.57));
        let cool = hex(self.skin * v(0.70, 0.60, 0.63));
        let k = 0.30 + 0.14 * self.child + 0.06 * self.old;
        add(format!("tint {red} near .190 -.135 .27 .105 soft .075 strength {k} mirror"));
        add(format!("tint {red} near 0 -.18 .43 .055 soft .04 strength {}", k * 1.0));
        add(format!("tint {red} near .34 -.06 -.06 .12 soft .05 strength .45 mirror"));
        add(format!("tint {red} near 0 -.45 .33 .06 soft .05 strength {}", k * 0.5));
        add(format!("tint {cool} near .137 -.045 .33 .062 soft .035 strength {} mirror", 0.18 + 0.32 * self.old));
        add(format!("tint {cool} near .072 .012 .32 .032 soft .025 strength .30 mirror"));
        if self.man > 0.5 && self.beard.is_none() && self.child < 0.1 {
            let blue = hex(self.skin * v(0.64, 0.64, 0.67));
            add(format!("tint {blue} below -.23 front .02 soft .06 strength .20"));
        }
        if self.old > 0.45 && near {
            let brown = hex(self.skin * v(0.66, 0.50, 0.42));
            add(format!("tint {brown} spots .055 .20 soft .01 strength {}", 0.26 * self.old));
        }
    }

    /// Folds where faces really fold: across the forehead, between the brows, around eyes and mouth.
    fn wrinkles(&self, add: &mut impl FnMut(String)) {
        let p = (0.35 + 0.85 * self.old) * (0.78 + 0.22 * self.man);
        let fine = |w: f32, k: f32| format!("w {} power {}", w * (0.75 + 0.5 * self.old), p * k);
        // From the nose around the mouth, the deepest of all.
        add(format!("crease .062 -.185 .36, .105 -.235 .34, .135 -.300 .31, .142 -.352 .285 {} mirror", fine(0.0105, 0.95)));
        // Two lines between the brows, bags under the eyes.
        add(format!("crease .030 .105 .345, .024 .068 .345, .030 .040 .335 {} mirror", fine(0.0065, 0.7)));
        add(format!("crease .072 -.048 .335, .120 -.074 .335, .178 -.058 .300 {} mirror", fine(0.0075, 0.75)));
        let rows = [(0.150, 0.150, 0.012), (0.190, 0.185, 0.010), (0.232, 0.165, -0.008), (0.128, 0.075, 0.006)];
        for (i, (y, x, bow)) in rows.iter().take(1 + (self.old * 3.4) as usize).enumerate() {
            let tilt = if i % 2 == 0 { 0.004 } else { -0.005 };
            add(format!("crease -{x} {} .27, -{} {} .33, 0 {y} .355, {} {} .33, {x} {} .27 {}", y - bow + tilt, x * 0.5, y + bow, x * 0.55, y + bow * 0.7, y - bow * 1.3, fine(0.0080, 0.62)));
        }
        if self.old > 0.3 {
            // Crow's feet.
            for (dy, l) in [(0.030, 0.050), (0.008, 0.066), (-0.016, 0.060), (-0.036, 0.046)] {
                add(format!("crease .196 {} .275, {} {} .235, {} {} .185 {} mirror", dy * 0.45 - 0.004, 0.196 + l * 0.6, dy * 1.3, 0.196 + l, dy * 2.2 - 0.004, fine(0.0050, 0.62)));
            }
            add(format!("crease .152 -.300 .30, .150 -.365 .285, .125 -.430 .28 {} mirror", fine(0.0085, 0.7)));
            add(format!("crease .195 -.105 .30, .222 -.175 .265, .215 -.260 .235 {} mirror", fine(0.0075, 0.55)));
            add(format!("crease .080 -.082 .345, .130 -.100 .33, .185 -.082 .30 {} mirror", fine(0.0050, 0.5)));
        }
        if self.old > 0.6 {
            // Small folds across the lips, and a net on the cheeks.
            for (x, y) in [(0.018, -0.268), (0.043, -0.272), (0.068, -0.280)] {
                add(format!("crease {x} {y} .385, {} {} .375 {} mirror", x * 1.06, y - 0.030, fine(0.0038, 0.6)));
            }
            for (x, y, l) in [(0.215, -0.150, 0.060), (0.238, -0.195, 0.070), (0.205, -0.215, 0.055), (0.245, -0.110, 0.05)] {
                add(format!("crease {x} {y} .26, {} {} .23, {} {} .20 {} mirror", x + 0.012, y - l * 0.5, x + 0.008, y - l, fine(0.0040, 0.45)));
            }
            add(format!("crease -.10 -.62 .06, 0 -.60 .09, .10 -.62 .06 {}", fine(0.008, 0.6)));
            add(format!("crease -.11 -.72 .03, 0 -.70 .06, .11 -.72 .03 {}", fine(0.008, 0.5)));
        }
    }

    fn hair(&self, add: &mut impl FnMut(String), near: bool) {
        let c = hex(self.hair);
        let dark = hex(self.hair * 0.45);
        self.hat(add);
        if self.cut == Cut::Bald {
            if near || self.old > 0.3 {
                add(format!("part hair hair {c} {dark} long .05 fluff .1\negg 0 -.02 -.20 .328 .15 .285\ncut box 0 -.1 .3 1 1 .55\ncomb 0 -1 -.3"));
            }
            return;
        }
        let man = self.man;
        let covered = matches!(self.hat, Some((Hat::Beanie | Hat::Cap | Hat::Brim, _)));
        let (long, fluff, curl) = match self.cut {
            Cut::Curly => (0.12, 0.6, 1.3),
            Cut::Afro => (0.05, 0.7, 2.0),
            Cut::Short => (0.13, 0.25, 0.22),
            Cut::Bun | Cut::Tail => (0.26, 0.05, 0.05),
            _ => (0.30, 0.12, 0.20),
        };
        // How far the hair stands off the skull.
        let grow = match self.cut {
            Cut::Afro => 0.130,
            Cut::Curly => 0.060,
            Cut::Short => 0.018 + 0.010 * (1.0 - self.old),
            Cut::Bun | Cut::Tail => 0.006,
            _ => 0.026,
        } * if covered { 0.25 } else { 1.0 };
        let thin = 0.012 * self.old;
        let (gx, gy) = (0.324 + grow - thin, 0.396 + grow - thin);
        add(format!("part hair hair {c} {dark} long {long} fluff {fluff} curl {curl}"));
        add(format!("egg 0 {} -.078 {gx} {gy} {}", 0.118 + grow * 0.25, 0.424 + grow - thin));
        match self.cut {
            Cut::Long => {
                // It falls over the ears, along the neck and onto the shoulders.
                add("chain .225 .30 .10 .10, .315 .08 .035 .078, .345 -.18 -.03 .092, .330 -.48 -.04 .104, .285 -.76 .02 .090, .250 -.98 .09 .040 blend .1 mirror".into());
                add("chain 0 .10 -.38 .18, 0 -.30 -.34 .22, 0 -.72 -.30 .18, 0 -.95 -.30 .07 blend .16".into());
                add("chain .19 -.10 -.28 .16, .20 -.50 -.24 .15, .18 -.86 -.22 .08 blend .14 mirror".into());
            }
            Cut::Bob => {
                add("chain .235 .28 .10 .10, .322 .06 .035 .080, .345 -.16 -.02 .095, .305 -.36 .03 .070, .275 -.44 .06 .030 blend .1 mirror".into());
                add("chain 0 .08 -.38 .19, 0 -.22 -.30 .20, 0 -.40 -.24 .09 blend .16\nchain .18 -.08 -.27 .16, .17 -.34 -.20 .11 blend .14 mirror".into());
            }
            Cut::Bun => add("ball 0 .20 -.560 .150 blend .05\negg 0 -.16 -.26 .25 .20 .19 blend .12".into()),
            Cut::Tail => add("egg 0 -.14 -.26 .25 .20 .19 blend .12\nchain 0 .14 -.50 .070, 0 .10 -.62 .105, 0 -.12 -.70 .110, .01 -.45 -.66 .085, .02 -.72 -.58 .022 blend .04".into()),
            Cut::Afro => add("egg 0 .02 -.17 .400 .330 .360 blend .1".into()),
            Cut::Curly => add("egg 0 -.10 -.20 .330 .270 .290 blend .12\nball .30 .02 .06 .095 blend .06 mirror".into()),
            _ => add("egg 0 -.13 -.255 .268 .215 .195 blend .1".into()),
        }
        // The face stays free, up to the line of the hair.
        let line = 0.282 + 0.030 * man * (1.0 + 0.9 * self.old) + 0.012 * self.own[2];
        let tied = matches!(self.cut, Cut::Bun | Cut::Tail);
        let (line, side, deep) = if tied { (0.272, 0.272, 0.29) } else if self.cut == Cut::Afro { (0.300, 0.272, 0.34) } else { (line, 0.270, 0.30) };
        add(format!("cut egg 0 {} .36 {side} {} {deep} blend .035", line - 0.42, 0.42));
        // Temples, and the hair in front of the ears.
        if !matches!(self.cut, Cut::Long | Cut::Bob) {
            add(format!("cut egg .31 {} .13 .10 .19 .165 blend .04 mirror", -0.135 - 0.02 * man));
            add("cut egg .34 -.075 -.03 .05 .085 .07 blend .03 mirror".into());
        }
        match self.cut {
            // Tied back: all hair runs to the knot.
            Cut::Bun => add("comb 0 .02 -1\ncomb 0 .75 -1 below .05 behind -.15".into()),
            Cut::Tail => add("comb 0 0 -1\ncomb 0 .6 -1 below .05 behind -.12\ncomb 0 -1 -.05 behind -.52".into()),
            Cut::Curly => add("comb from .07 .52 .10".into()),
            Cut::Afro => add("comb from 0 .10 -.10".into()),
            // From a parting to both sides, clear of the eyes, then down.
            Cut::Long | Cut::Bob => {
                add("comb from .06 .56 .06\ncomb .85 -.75 -.30 front .04 right .06 above 0\ncomb -.85 -.75 -.30 front .04 left .06 above 0\ncomb 0 -1 -.06 below .05".into());
                add(if self.cut == Cut::Bob { "comb -.35 -1 .15 below -.25 right 0\ncomb .35 -1 .15 below -.25 left 0".into() } else { "comb -.12 -1 .25 below -.55 right 0 front -.1\ncomb .12 -1 .25 below -.55 left 0 front -.1".into() });
                add(format!("tint {} near 0 .56 .10 .10 soft .06 strength .35", hex(self.hair * 0.4)));
            }
            _ => {
                // Combed to one side from a parting; short at the ears and in the neck.
                let q = if self.own[4] > 0.0 { 1.0 } else { -1.0 };
                add(format!("comb {} -.10 .22\ncomb from {} .52 .02 behind .10\ncomb 0 -1 -.35 below .12", 0.9 * q, 0.10 * -q));
                add(format!("trim {} below .16 soft .10\ntrim .45 near 0 .30 .33 .12 soft .05", mix(0.55, 0.34, man)));
            }
        }
    }

    fn hat(&self, add: &mut impl FnMut(String)) {
        let Some((kind, c)) = self.hat else { return };
        let (ink, dark) = (hex(c), hex(c * 0.5));
        match kind {
            Hat::Brim => {
                add(format!("part hat cloth {ink} {dark}"));
                add("lathe 0 .225 -.050, 0 .54, .010 .545, .022 .42, .10 .385, .22 .355, .285 .27, .305 .02 tilt -6 smoothed".into());
                add("cut lathe 0 .190 -.050, 0 .36, .20 .33, .25 .02 tilt -6 smoothed".into());
                add(format!("tint {} above .245 below .325 soft .008 strength .8", hex(c * 0.30)));
                add("crease 0 .54 .18, 0 .515 -.05, 0 .54 -.28 w .05 power .8".into());
            }
            Hat::Cap => {
                add(format!("part hat cloth {ink} {dark}"));
                add("egg 0 .235 -.055 .355 .285 .425\ncut box 0 .02 0 2 .40 2".into());
                add("leaf 0 .235 .28 .20, 0 .225 .42 .215, 0 .195 .56 .19 face 0 1 .25 cup -.35 thick .022 blend .02".into());
                add("crease 0 .52 .05, 0 .47 .25, 0 .32 .36 w .008\ncrease 0 .52 -.05, .24 .40 .03, .345 .24 .06 w .008 mirror\nball 0 .520 -.055 .020".into());
            }
            Hat::Beanie => {
                add(format!("part hat cloth {ink} {dark} lumpy .02"));
                add("egg 0 .225 -.070 .372 .345 .445\ncut box 0 -.03 0 2 .42 2\nlathe 0 .150 -.070, 0 .375, .02 .388, .10 .388, .125 .372 smoothed blend .01".into());
                add(format!("tint {dark} stripes .035 axis x strength .30\nfolds 0 .42 -.05 .34 way .2 1 0 w .06 power .6"));
            }
            Hat::Cloth => {
                add(format!("part hat cloth {ink} {dark}"));
                add("egg 0 .105 -.080 .362 .435 .455\nchain .335 -.05 -.02 .060, .300 -.30 .045 .062, .150 -.475 .150 .055, 0 -.520 .175 .050 blend .10 mirror\nchain 0 -.1 -.32 .19, 0 -.45 -.22 .20, 0 -.68 -.14 .17 blend .16".into());
                add("cut egg 0 -.130 .36 .262 .400 .33 blend .03".into());
                add("folds .24 -.22 .02 .28 way .4 .2 1 w .07 power 1\nfolds -.24 -.22 .02 .28 way -.4 .2 1 w .07 power 1\nfolds 0 -.50 .10 .22 way 0 1 .3 w .05 power 1.1".into());
            }
        }
    }
}
