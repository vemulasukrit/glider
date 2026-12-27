//! What the scene language promises: it forgives, it repeats itself exactly, and no text can hang it.

use std::time::{Duration, Instant};

use glider_artist::{HOW, paint};

const SMALL: &str = "picture 3:2 seed 3\nground grass\ngroup bird\n  part body feathers #884422\n    egg 0 .6 0 .4 .5 .6\n    eye .2 .8 .4 .08 mirror\n  part foot skin\n    rod .1 0 0 .03 .1 .3 0 .03 mirror\n";

#[test]
fn the_same_words_give_the_same_picture() {
    let (a, b) = (paint(SMALL, 240, 160).unwrap(), paint(SMALL, 240, 160).unwrap());
    assert!(a.rgba == b.rgba, "the picture changed");
    assert_eq!((a.wide, a.tall), (240, 160));
    assert_eq!(a.rgba.len(), 240 * 160 * 4);
    assert_eq!(a.near.len(), 240 * 160);
    assert!(a.warnings.is_empty(), "{:?}", a.warnings);
    let other = paint(&SMALL.replace("seed 3", "seed 4"), 240, 160).unwrap();
    assert!(a.rgba != other.rgba, "the seed does nothing");
}

#[test]
fn strange_words_are_skipped_and_named_in_one_line() {
    let p = paint(&format!("Sure, here is your bird!\n```\n{SMALL}\n  wobble 3 4\n  ball 0 0 0 .2 fluffiness 7\n```"), 120, 80).unwrap();
    assert_eq!(p.warnings.len(), 1, "{:?}", p.warnings);
    for w in ["sure", "wobble", "fluffiness"] {
        assert!(p.warnings[0].contains(w), "{w} is not in {:?}", p.warnings);
    }
}

#[test]
fn a_text_without_a_scene_is_an_error() {
    assert!(paint("", 100, 100).is_err());
    assert!(paint("I cannot draw that.", 100, 100).is_err());
    assert!(paint(SMALL, 0, 10).is_err());
}

#[test]
fn the_instruction_is_short_and_its_example_is_understood() {
    assert!(HOW.len() / 4 <= 1100, "{} tokens", HOW.len() / 4);
    let example = HOW.split("EXAMPLE\n").nth(1).expect("an example");
    let p = paint(example, 180, 120).unwrap();
    assert!(p.warnings.is_empty(), "{:?}", p.warnings);
}

#[test]
fn near_things_come_after_far_ones() {
    let p = paint(SMALL, 120, 80).unwrap();
    assert_eq!(p.near[60], 0, "the sky is the farthest");
    assert!(p.near[79 * 120 + 60] > 200, "the ground in front is near");
}

/// The most memory this process ever used, in megabytes.
#[cfg(windows)]
fn peak() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        rest: [usize; 7],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, out: *mut Memory, size: u32) -> i32;
    }
    let mut m = Memory { size: size_of::<Memory>() as u32, ..Memory::default() };
    // SAFETY: the struct has the layout and the size that the call is told.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.size) };
    m.peak >> 20
}

#[test]
fn no_text_can_hang_it_or_eat_the_memory() {
    let many = |s: &str, n: usize| s.repeat(n);
    let trees = "conifers 200000 area -5 -9 5 5 size 90 9000\ngrass 200000 size 900 9000\n";
    let bombs: Vec<(&str, String)> = vec![
        ("copies of copies", "group a\n  copy a at 1 0 0\n  copy a at 0 1 0\n  ball 0 0 0 1 times 400 step .1 0 0 ring 200 axis z\nend\n".into()),
        ("shapes in one place", format!("part p fur long .001\n{}", many("ball 0 0 0 1\n", 9000))),
        ("parts in one place", many("part p skin lumpy .3 .01\nball 0 0 0 1\n", 900)),
        ("forests", many(trees, 14)),
        ("deep groups", many("group g size 1000 at 9999 9999 9999\n", 3000)),
        ("wild numbers", "camera look 1e30 nan inf away 0 lens 0 up 999\nball 1e38 0 0 1e38\negg 0 0 0 0 0 0\ncone 0 0 0 0, 0 0 0 0\nleaf 0 0 0 0, 0 0 0 0\nlathe 0 0 0, 0 0, 0 0\nhoop 0 0 0 0 0\nbox 0 0 0 0 0 0\neye 0 0 0 0\nchain 1 1 1 1, 1 1 1 1, 1 1 1 1\n".into()),
        ("creases and tints", format!("part p skin\nball 0 0 0 1\n{}{}", many("crease 0 0 1, .1 .1 1, .2 .3 1, .3 .1 1, .4 .9 1 w 5\n", 900), many("tint #fff patches .01 .5 spots .01 cracks .01 bands 99 edges hollows\n", 900))),
        ("lines", format!("{}ball 0 0 0 1\n{}{}", many("part p fur\nball 0 0 0 1\n", 300), many("line 0 0 1, 1 0 1, 0 1 1, 1 1 1, 0 0 1, 1 0 1 w 900\n", 4000), many("whiskers 0 0 1 200 long 900 mirror\n", 900))),
        ("smoke", format!("ball 0 0 0 1\n{}", many("smoke 0 0 0 9, 0 9 0 9, 0 0 9 9, 9 9 9 9\n", 90))),
        ("svg", format!("ball 0 0 0 1\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 9 9\"><g id=\"a0\"><rect width=\"9\" height=\"9\"/></g>{}</svg>", (0..40).map(|i| format!("<g id=\"a{}\"><use xlink:href=\"#a{i}\"/><use xlink:href=\"#a{i}\"/></g>", i + 1)).collect::<String>())),
        ("noise", (0..60_000u32).map(|i| char::from_u32(32 + i.wrapping_mul(2_654_435_761) % 900).unwrap_or('x')).collect()),
        ("water and marks", format!("ground water wet 1 bumps 99\nsize 1\n{}", many("mark w 40 0 0, 100 100, 0 100, 100 0, 50 50\n", 3000))),
    ];
    for (name, text) in bombs {
        let t = Instant::now();
        let _ = paint(&text, 300, 200);
        println!("{name}: {:.1} s, peak {} MB", t.elapsed().as_secs_f32(), peak());
        assert!(t.elapsed() < Duration::from_secs(90), "{name} took {:?}", t.elapsed());
    }
    let p = paint("ball 0 0 0 1", 60_000, 60_000).unwrap();
    assert!(p.wide <= 2400 && p.tall <= 2400);
    #[cfg(windows)]
    assert!(peak() < 1800, "{} MB", peak());
}

/// Paints a few lines small and returns what the painter had to say about them.
fn notes(lines: &str) -> Vec<String> {
    paint(&format!("picture 3:2 seed 5\n{lines}"), 150, 100).unwrap().warnings
}

#[test]
fn ready_made_faces_and_people_are_understood_in_every_form() {
    for (i, face) in [
        "woman age 82 #b98a72 hair #b5aea4 bun eyes #51473c smile .3 coat #4d6076",
        "man age 60 bald beard #888888 hat #223344",
        "child curly closed smile",
        "girl long gaze 1 0 3 lips #aa3333",
        "old man thin moustache",
        "young man fat short",
    ]
    .iter()
    .enumerate()
    {
        let said = notes(&format!("time studio\nbackdrop #444444 #111111\ncamera look face fill .7\nface {face}\n  tint #ff0000 below -.4\n"));
        assert!(said.is_empty(), "face {i}: {said:?}");
    }
    let said = notes("ground asphalt wet .5\nperson man at -1 0 0 walk coat #223344 umbrella #aa2222\nperson woman at 0 0 0 stand skirt #334455 hat\nperson child at 1 0 0 sit high 1.1\n");
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn windows_letters_hulls_walls_and_rows_are_understood() {
    let said = notes(
        "time night\nground asphalt wet .7\nmist .4 high 1\nrain 80\npart walls brick #6b3a2c\n  box 0 3 -2 12 6 1\npart porch tiles #887766\n  box 4 .2 0 2 .4 2\npart front plaster #aaa090\n  box -5 1 0 1 2 1\n\
         window -2 1.5 -1.45 1 1.4 #ffb050 shop panes 2 3 times 3 step 1.5 0 0 times 2 step 0 2 0\nwindow 3 4 -1.45 1 1 #ffb050 home\nwindow 4.5 4 -1.45 1 1 dark\ntext \"OPEN 24\" at 0 5.4 -1.4 high .5 #ff3080 glow\n\
         group car at 0 0 1.5 turn 60\n  part body paint #d0a020 gloss 1\n    hull 0 .6 1.6 1.2 .4, 0 .7 0 1.4 .7, 0 .6 -1.6 1.2 .4 square .7\n  part lamps glow #fff0c0 power 3\n    ball .4 .6 1.6 .12 mirror\n",
    );
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn what_nobody_can_see_is_named() {
    let said = notes("part stone stone #888888\n  ball 0 1 0 1\npart pearl glow #ffffff\n  ball 0 1 0 .2\n");
    assert!(said.iter().any(|w| w.contains("pearl") && !w.contains("stone")), "{said:?}");
}

#[test]
fn a_glowing_sign_keeps_its_colour() {
    let p = paint("picture 1:1 seed 1\ntime night\nground asphalt\npart sign glow #ff8010\n  box 0 1 0 2 2 .1\n", 90, 90).unwrap();
    let i = (40 * 90 + 45) * 4;
    let (r, g, b) = (p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]);
    assert!(r > 200 && (90..200).contains(&g) && b < 110, "orange came out as {r} {g} {b}");
}

#[test]
fn the_body_is_framed_and_not_only_its_nose() {
    let p = paint("picture 1:1 seed 1\ntime day\npart body paint #c02020\n  egg 0 1 0 1 1 1\npart nose paint #101010\n  ball 0 1 1 .08\n", 90, 90).unwrap();
    // Around the small nose there must be body, and around the body there must be sky.
    let red = |x: usize, y: usize| p.rgba[(y * 90 + x) * 4] as i32 - p.rgba[(y * 90 + x) * 4 + 2] as i32;
    assert!(red(60, 45) > 60, "no body beside the nose");
    assert!(red(2, 2) < 40, "the body fills the corner");
}
