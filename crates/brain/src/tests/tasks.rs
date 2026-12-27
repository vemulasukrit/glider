//! Tasks from the first word to the last step.

use super::*;

#[tokio::test(start_paused = true)]
async fn a_mail_is_written_and_every_step_is_checked() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"Friday\"\nset 3 \"At 4?\"\nexpect 1 = \"maya\"\ndone \"Draft is ready\""]);
    s.ask("write to Maya that we meet on Friday at 4").await;
    assert_eq!(s.done(), ["write To = Maya", "write Subject = Friday", "write Body = At 4?"]);
    assert!(s.face.has("DONE Draft is ready"));
    assert_eq!(s.told().len(), 1, "one turn was enough");
    let told = &s.told()[0];
    assert!(told.starts_with("SCREEN front window: \"New message\"") && told.ends_with("USER: write to Maya that we meet on Friday at 4"), "{told}");
    assert!(told.contains("NOW: Thursday 24 December 2026, 18:00"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn a_line_runs_before_the_next_one_is_written() {
    let turn = Turn { word_ms: 30, ..Turn::says("press \"Attach\"\npress \"Urgent\"\nset \"Body\" \"one two three four five six seven eight nine ten\"\ndone \"Ready\"") };
    let s = stage_with(mail(), vec![turn], Vec::new());
    s.say("attach something and fill this in");
    s.until("the first press", |s| s.done().contains(&"press Attach".to_string())).await;
    assert!(s.at() < 0.35, "the whole answer takes 0.5 s, the first press came at {}", s.at());
    assert!(!s.done().iter().any(|l| l.starts_with("write")));
    s.over().await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_step_drops_the_rest_and_the_model_hears_why() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\npress \"Discard draft\"\nset \"Subject\" \"never\"\ndone \"x\"", "press \"Attach\"\ndone \"Ready\""]);
    s.ask("fill it in and attach").await;
    assert_eq!(s.done(), ["write To = Maya", "press Attach"]);
    let second = &s.told()[1];
    assert!(second.starts_with("ran: set edit \"To\" ok\n"), "{second}");
    assert!(second.contains("FAILED: press \"Discard draft\" -> there is no \"Discard draft\" here"), "{second}");
    assert!(second.contains("~ [1] edit \"To\" = \"Maya\"") && !second.contains("[5]") && !second.contains("USER"), "only what changed: {second}");
}

#[tokio::test(start_paused = true)]
async fn a_broken_line_comes_back_corrected() {
    let s = stage(mail(), &["press \"Attach\"\npres 14\npress \"Urgent\"", "done \"Ready\""]);
    s.ask("attach it").await;
    assert_eq!(s.done(), ["press Attach"]);
    assert!(s.told()[1].contains("BROKEN: pres 14 -> there is no line \"pres\", write for example: press 14"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn known_commands_need_no_model() {
    let s = stage(mail(), &[]);
    let wishes = [
        "scroll down", "scroll up", "scroll down a bit", "page down", "page up", "go to the top", "go to the bottom", "next tab", "previous tab", "new tab", "reopen tab",
        "go back", "go forward", "refresh", "copy", "paste", "cut", "redo", "select all", "save", "zoom in", "zoom out", "reset zoom", "full screen", "press escape",
        "press tab", "show desktop", "switch window", "minimize", "maximize", "snap left", "snap right", "open notepad", "click Attach", "press the attach button",
        "scroll left", "scroll right", "undo", "do that again", "clear the screen",
    ];
    for wish in wishes {
        // The mail window is in front each time.
        s.desk.change(|scene| *scene = mail());
        s.wait(1000).await;
        s.ask(wish).await;
    }
    for wish in ["what time is it", "what did you change", "faster", "thank you", "what are you waiting for"] {
        s.say(wish);
        s.wait(200).await;
    }
    assert!(s.model.heard().is_empty() && !s.face.has("TROUBLE"), "{:?}", s.told());
    assert!(s.done().contains(&"key ctrl+z".to_string()) && s.done().contains(&"press Attach".to_string()), "{:?}", s.done());
    assert!(s.face.has("bubble: It is 18:0") && s.face.has("hurry 1.6") && s.face.has("My last steps"));
}

#[tokio::test(start_paused = true)]
async fn a_known_command_that_fails_goes_to_the_model() {
    let s = stage(mail(), &["open \"notepad\"\ndone \"Notepad is open\""]);
    s.ask("open missing app").await;
    let told = &s.told()[0];
    assert!(told.contains("FAILED: open \"missing app\" -> there is no program") && told.ends_with("USER: open missing app"), "{told}");
    assert_eq!(s.done(), ["open missing app", "open notepad"]);
}

#[tokio::test(start_paused = true)]
async fn a_recipe_runs_without_a_model_until_a_step_fails() {
    let s = stage(mail(), &["done \"Ready\""]);
    *s.mind.ready.lock().unwrap() = vec!["set edit \"To\" \"Maya\"".into(), "press button \"Attach\"".into()];
    s.ask("the usual mail to Maya").await;
    assert_eq!((s.done().len(), s.told().len()), (2, 0));
    s.mind.ready.lock().unwrap().push("press \"Archive\"".into());
    s.ask("the usual mail to Maya").await;
    let told = &s.told()[0];
    assert!(told.contains("ran: set edit \"To\" ok | press button \"Attach\"") && told.contains("FAILED: press \"Archive\""), "{told}");
}

#[tokio::test(start_paused = true)]
async fn a_known_dead_end_is_never_tried_again() {
    let s = stage(mail(), &["press \"Attach\"", "done \"Told you\""]);
    *s.mind.dead_end.lock().unwrap() = Some(("press button \"Attach\"".into(), "the file window never opens, use drag".into()));
    s.ask("attach the report").await;
    assert!(s.done().is_empty());
    assert!(s.told()[1].contains("this is known to fail here: the file window never opens, use drag"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn more_words_and_other_words() {
    let slow = |text: &str| Turn { wait_ms: 500, ..Turn::says(text) };
    let s = stage_with(mail(), vec![slow("set \"To\" \"Maya\"\ndone \"Ready\""), slow("set \"To\" \"Maya\"\nset \"Subject\" \"Hi\"\ndone \"Ready\"")], Vec::new());
    s.say("write to Maya");
    s.wait(200).await;
    s.say("and make the subject hi");
    s.over().await;
    assert_eq!(s.done(), ["write To = Maya", "write Subject = Hi"], "the answer to all of his words was used, and nothing ran twice");
    assert!(s.told()[1].ends_with("MORE: and make the subject hi"), "{}", s.told()[1]);

    let s = stage_with(mail(), vec![slow("set \"To\" \"Maya\"\ndone \"Ready\""), slow("set \"To\" \"Tom\"\ndone \"Ready\"")], Vec::new());
    s.say("write to Maya");
    s.wait(200).await;
    s.say("no, to Tom");
    s.over().await;
    assert_eq!(s.done(), ["write To = Tom"], "the first answer was dropped");
    assert!(s.told()[1].ends_with("CHANGED: no, to Tom"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn after_a_stop_the_model_knows_what_ran() {
    let turn = Turn { word_ms: 600, ..Turn::says("press \"Attach\"\nset \"To\" \"Maya\"\nset \"Subject\" \"x\"\nset \"Body\" \"y\"\ndone \"z\"") };
    let s = stage_with(mail(), vec![turn, Turn::says("done \"Ready\"")], Vec::new());
    s.say("fill all of it in");
    s.until("two steps", |s| s.done().len() == 2).await;
    s.brain.send(Command::Stop);
    s.wait(3000).await;
    assert_eq!(s.done().len(), 2, "nothing ran after the stop");
    assert!(s.face.has("silent") && s.face.has("[Idle]"));
    s.ask("where were we with this mail").await;
    let told = &s.told()[1];
    assert!(told.contains("The user stopped the last task. ran: press button \"Attach\"") && told.contains("set edit \"To\" ok"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn rules_run_in_code_and_waiting_is_free() {
    let s = stage(mail(), &["when window \"Upload finished\" do press \"Close\"\nsay \"I watch it.\""]);
    s.ask("close it when the upload is finished").await;
    assert!(s.face.has("DONE Watching"));
    // Eight hours on the pretend clock.
    tokio::time::sleep(Duration::from_secs(8 * 3600)).await;
    assert_eq!((s.told().len(), s.done().len()), (1, 0));
    s.desk.change(|scene| *scene = window("uploader", "Upload finished", vec![item(50, Kind::Button, "Close")]));
    s.until("the press", |s| s.done() == ["press Close"]).await;
    assert_eq!(s.told().len(), 1, "no model was asked");
}

#[tokio::test(start_paused = true)]
async fn a_rule_reacts_to_a_colour_within_two_frames() {
    let s = stage(mail(), &["look", "always when color #20c040 in @10,10,50,20 do press \"Attach\""]);
    s.ask("press attach every time the light turns green").await;
    s.wait(500).await;
    assert!(s.done().is_empty());
    let before = s.at();
    s.desk.paint([0x22, 0xc0, 0x3e]);
    while s.done().is_empty() {
        s.wait(1).await;
    }
    assert!(s.at() - before <= 0.067, "{}", s.at() - before);
    s.wait(2000).await;
    assert_eq!(s.done().len(), 1, "once for every time it turns green");
    s.desk.paint([0, 0, 0]);
    s.wait(500).await;
    s.desk.paint([0x22, 0xc0, 0x3e]);
    s.until("the second press", |s| s.done().len() == 2).await;
}

#[tokio::test(start_paused = true)]
async fn time_comes_from_the_clock_of_this_pc() {
    let s = stage(mail(), &["when at 18:30 do wake \"half past six\"", "say \"Time to go.\"\ndone \"Reminded\""]);
    s.ask("tell me kindly when it is half past six, with a word about the mail").await;
    s.wait(29 * 60 * 1000).await;
    assert_eq!(s.told().len(), 1);
    s.wait(2 * 60 * 1000).await;
    assert!(s.face.has("Time to go."));
    assert!(s.told()[1].contains("NOTE: a rule of yours has fired: half past six") && s.told()[1].contains("USER said earlier: tell me kindly"), "{}", s.told()[1]);
    s.say("remind me in 10 minutes to call Tom");
    s.wait(9 * 60 * 1000).await;
    assert!(!s.face.has("call Tom"));
    s.wait(70 * 1000).await;
    let said = s.face.log().iter().filter(|l| *l == "voice: Reminder: call Tom").count();
    assert_eq!(said, 1);
    assert_eq!(s.told().len(), 2, "a reminder needs no model");
}

#[tokio::test(start_paused = true)]
async fn until_repeats_a_step_and_never_once_too_often() {
    let pages = window("viewer", "Page 1", vec![item(1, Kind::Button, "Next"), item(2, Kind::Text, "1")]);
    let s = stage(pages, &["until text \"5\" do press \"Next\"\ndone \"On page 5\""]);
    s.desk.on_press(1, |scene| {
        let n: u32 = scene.items[1].name.parse().unwrap();
        scene.items[1].name = (n + 1).to_string();
    });
    s.ask("go to page 5").await;
    assert_eq!((s.done().len(), s.desk.scene().items[1].name.as_str(), s.told().len()), (4, "5", 1));

    let stuck = window("viewer", "Page 1", vec![item(1, Kind::Button, "Next")]);
    let s = stage(stuck, &["until text \"5\" do press \"Next\"\ndone \"x\"", "done \"The last page is 1\""]);
    s.ask("go to page 5").await;
    assert_eq!(s.done().len(), 5, "it notices that nothing changes");
    assert!(s.told()[1].contains("repeating it changes nothing any more"), "{}", s.told()[1]);
}

#[tokio::test(start_paused = true)]
async fn scrolling_goes_on_while_the_picture_moves() {
    // The list of controls says nothing about where the page is. Only the picture does.
    let s = stage(mail(), &["until color #20c040 in @0,0,600,300 do scroll down 5\ndone \"Found the green part\"", "look", "until color #20c040 in @0,0,600,300 do scroll down 5\ndone \"Found\""]);
    s.desk.on_scroll(|n, colour| *colour = if n < 9 { [n as u8 * 10, 0, 0] } else { [0x20, 0xc0, 0x40] });
    s.ask("look at this page").await;
    s.ask("find the green part").await;
    assert_eq!(s.done().len(), 9, "{:?}", s.told().last());
}

#[tokio::test(start_paused = true)]
async fn each_goes_through_all_of_them() {
    let list = window("shop", "Cart", (1..=6).map(|n| item(n, Kind::Button, "Mark as read")).collect());
    let s = stage(list, &["each \"Mark as read\" do press it\ndone \"All read\""]);
    s.ask("mark all of them as read").await;
    assert_eq!((s.done().len(), s.told().len()), (6, 1));
}

#[tokio::test(start_paused = true)]
async fn done_is_only_believed_after_an_effect() {
    let scene = Scene { thin: true, ..window("game", "Chess", vec![item(1, Kind::Button, "Undo move")]) };
    let s = stage(scene, &["press \"Undo move\"\ndone \"Taken back\"", "done \"It does not work here\""]);
    s.ask("take the move back").await;
    assert!(s.told()[1].contains("NOT DONE: press button \"Undo move\" had no effect"), "{}", s.told()[1]);
    assert!(s.face.has("DONE It does not work here") && !s.face.has("Taken back"));
    assert_eq!(s.opened.lock().unwrap().last().unwrap().model, "claude-opus-5-6", "a wrong done brings in the strong model");
}

#[tokio::test(start_paused = true)]
async fn being_stuck_is_noticed_and_said() {
    let answers = vec!["press \"Ghost\""; 40];
    let s = stage(mail(), &answers);
    s.ask("press the ghost").await;
    assert!(s.face.has("TROUBLE I am stuck"));
    let turns = s.told().len();
    assert!((6..=20).contains(&turns), "{turns}");
    let models: Vec<String> = s.opened.lock().unwrap().iter().map(|o| o.model.clone()).collect();
    assert_eq!(models, [Settings::default().model.as_str(), "claude-opus-5-6"], "the strong model is asked once");
    let summary = s.told().into_iter().find(|t| t.starts_with("BEFORE: ")).unwrap();
    assert!(summary.contains("- press the ghost") && summary.contains("press \"Ghost\" -> failed"), "{summary}");
}

#[tokio::test(start_paused = true)]
async fn the_quick_model_can_ask_for_help() {
    let s = stage(mail(), &["hard \"needs geometry\"", "done \"Solved\"", "done \"Again quick\""]);
    s.ask("solve this").await;
    assert!(s.told()[1].contains("the quick model gave up: needs geometry") && s.told()[1].contains("SCREEN front window"), "{}", s.told()[1]);
    s.ask("and another one").await;
    assert_eq!(s.opened.lock().unwrap().len(), 2, "the quick conversation was kept");
    assert!(s.told()[2].contains("A stronger model took over"), "{}", s.told()[2]);
}

#[tokio::test(start_paused = true)]
async fn the_user_takes_over_and_gives_back() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\nset \"Subject\" \"Hi\"\ndone \"x\"", "set \"Subject\" \"Hi\"\ndone \"Ready\""]);
    s.desk.block(Blocked::UserTookOver);
    s.say("write to Maya about it");
    s.until("the pause", |s| s.face.has("[YourTurn]")).await;
    s.wait(60_000).await;
    assert_eq!((s.told().len(), s.done().len()), (1, 0));
    s.desk.change(|scene| scene.items[0].value = Some("Maya Chen".into()));
    s.say("okay carry on");
    s.over().await;
    let told = &s.told()[1];
    assert!(told.contains("the user took the mouse") && told.contains("~ [1] edit \"To\" = \"Maya Chen\""), "{told}");
    assert_eq!(s.done(), ["write Subject = Hi"]);
}

#[tokio::test(start_paused = true)]
async fn teaching_waits_for_the_users_own_press() {
    let s = stage(mail(), &["spotlight 5\nsay \"Press Attach.\"\nuntil user 5\ndone \"You did it\""]);
    s.say("teach me how to attach a file");
    s.until("the first word", |s| s.face.has("Press Attach.")).await;
    // Something else on the screen moves. That is not the user.
    s.desk.change(|scene| scene.items[4].name = "Attach file".into());
    s.wait(10_000).await;
    assert!(!s.face.has("DONE") && s.face.has("show Circle"), "after 8 s it shows the place once more");
    assert!(s.face.moods.lock().unwrap().iter().any(|m| m.live));
    let area = s.desk.scene().items[4].area;
    *s.mouse.lock().unwrap() = Some(area.center());
    s.over().await;
    assert_eq!((s.told().len(), s.done().len()), (1, 0), "Glider pressed nothing");
}

#[tokio::test(start_paused = true)]
async fn drawings_start_early_and_can_be_taken_back() {
    let svg = "draw pen <<\n<svg viewBox=\"0 0 9 9\"><path d=\"M0 0L1 1\"/> <path d=\"M1 1L2 2\"/> </svg>\n>>\ndone \"Drawn\"";
    let s = stage_with(mail(), vec![Turn { word_ms: 100, ..Turn::says(svg) }], Vec::new());
    s.say("draw a small zigzag");
    s.until("the first line", |s| !s.face.drawings.lock().unwrap().is_empty()).await;
    assert!(!s.face.has("DONE"));
    s.over().await;
    assert_eq!(s.face.drawings.lock().unwrap().len(), 2);
    s.say("undo that");
    s.until("the undo", |s| s.face.has("undo drawing")).await;
}

#[tokio::test(start_paused = true)]
async fn the_last_change_can_be_put_back() {
    let s = stage(mail(), &["set \"To\" \"Maya\"\ndone \"Ready\""]);
    s.desk.change(|scene| scene.items[0].value = Some("Tom".into()));
    s.ask("change the name to Maya").await;
    s.say("undo that");
    s.until("the old name", |s| s.desk.value(1) == "Tom").await;
}

#[tokio::test(start_paused = true)]
async fn a_picture_comes_with_every_question_but_never_the_same_twice() {
    let s = stage(mail(), &["done \"a\"", "look 5", "done \"b\"", "look", "press @320,180 \"the middle\"\ndone \"c\""]);
    let pictures = |s: &Stage, n: usize| s.model.heard()[n].iter().filter(|i| matches!(i, Input::Picture(_))).count();
    s.ask("fill in the usual").await;
    s.ask("read the button").await;
    s.ask("press the middle").await;
    assert_eq!((0..5).map(|n| pictures(&s, n)).collect::<Vec<_>>(), [1, 0, 1, 0, 1]);
    assert_eq!(s.done(), ["press @641,361"], "a place in the picture became a place on the screen");
}

#[tokio::test(start_paused = true)]
async fn trouble_with_the_model_is_said_in_one_sentence() {
    let turns = vec![Turn::fails(ChatError::Busy(3)), Turn::says("done \"Ready\""), Turn::fails(ChatError::Money("Your Claude plan's limit is reached. It opens again at 15:00.".into())), Turn::fails(ChatError::Full), Turn::says("done \"Fresh\"")];
    let s = stage_with(mail(), turns, Vec::new());
    s.ask("fill in the usual").await;
    assert!(s.at() >= 3.0 && s.face.has("DONE Ready") && s.told()[1].ends_with("USER: fill in the usual"));
    s.ask("fill in the other one").await;
    assert!(s.face.has("TROUBLE Your Claude plan's limit is reached. It opens again at 15:00."));
    s.ask("scroll down").await;
    assert!(s.done().contains(&"scroll 5 0".to_string()), "known commands still work");
    s.ask("fill in the third one").await;
    assert!(s.face.has("DONE Fresh") && s.told()[4].contains("SCREEN front window") && s.told()[4].ends_with("USER: fill in the third one"), "{}", s.told()[4]);
}

#[tokio::test(start_paused = true)]
async fn somebody_new_in_the_middle_of_a_task_hears_what_the_user_wants() {
    let turns = vec![Turn::says("set \"To\" \"Maya\"\nlook"), Turn::fails(ChatError::Full), Turn::says("done \"Ready\"")];
    let s = stage_with(mail(), turns, Vec::new());
    s.ask("write to Maya that I am late").await;
    let last = s.told().last().cloned().unwrap();
    assert!(s.face.has("DONE Ready") && last.contains("The user said so far") && last.contains("write to Maya that I am late"), "{last}");
}

#[tokio::test(start_paused = true)]
async fn help_cards_and_tools() {
    let pc: Arc<dyn Deck> = Arc::new(glider_tools::PcDeck::new(&Settings::default()));
    let s = stage_with(mail(), vec![Turn::says("help files"), Turn::says("help files\nuse fly {}"), Turn::says("remember \"likes short mails\"\ndone \"Ready\"")], vec![pc]);
    s.ask("sort my files").await;
    assert!(s.told()[1].contains("CARD files: use files {json}") && s.told()[2].contains("you have it already"), "{:?}", s.told());
    assert!(s.told()[2].contains("RESULT fly: There is no tool called fly."), "{}", s.told()[2]);
    assert_eq!(*s.mind.remembered.lock().unwrap(), ["likes short mails"]);
}

#[tokio::test(start_paused = true)]
async fn another_program_uses_the_same_hands() {
    let s = stage(mail(), &[]);
    let deck = s.brain.deck();
    let go = async |lines: &str| deck.call("do", serde_json::json!({ "lines": lines }), &Stop::new()).await;
    let first = deck.call("see", serde_json::json!({}), &Stop::new()).await;
    assert!(first.text.contains("[4] button \"Send\"") && !first.failed);
    let done = go("set \"To\" \"Maya\"\npress \"Attach\"").await;
    assert!(done.text.starts_with("ran: set edit \"To\" ok | press button \"Attach\"") && done.text.contains("~ [1]") && !done.text.contains("[4]"), "{}", done.text);
    let bad = go("press \"Nothing\"\npress \"Attach\"").await;
    assert!(bad.failed && bad.text.contains("FAILED: press \"Nothing\"") && s.done().len() == 2, "{}", bad.text);
    // The other program cannot say yes for the user.
    *s.face.decision.lock().unwrap() = Some(Decision::No);
    let sent = go("press \"Send\"").await;
    assert!(sent.failed && sent.text.contains("REFUSED") && s.done().len() == 2, "{}", sent.text);
}

#[tokio::test(start_paused = true)]
async fn the_brain_ends_with_its_last_handle() {
    let s = stage(mail(), &["when window \"x\" do look"]);
    s.ask("wait for x").await;
    let (desk, brain) = (s.desk.clone(), s.brain.clone());
    drop(s);
    drop(brain);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let reads = desk.looked();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(desk.looked(), reads, "nobody watches any more");
}

#[tokio::test(start_paused = true)]
async fn a_picture_is_copied_without_the_model_drawing_it() {
    let s = stage(mail(), &["look", "use paint {\"from\":\"@0,0,320,180\",\"to\":\"@320,180,320,180\"}\ndone \"Painted\""]);
    s.ask("copy this photo next to it").await;
    assert!(s.face.has("copies to Area { x: 640, y: 360, w: 640, h: 360 }"), "{:?}", s.face.log());
}

/// An expert tool that measures its own work.
struct Expert;

#[async_trait::async_trait]
impl Deck for Expert {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool { name: "expert".into(), about: "Runs a script in a program and measures the result.".into(), schema: serde_json::json!({"type": "object"}) }]
    }
    async fn call(&self, _: &str, input: serde_json::Value, _: &Stop) -> CallResult {
        let is_right = input["script"].as_str().unwrap_or_default().contains("makeBox(10, 20, 30)");
        let text = if is_right { "OK: volume 6000 mm3" } else { "WRONG: volume 6200 mm3, wanted 6000 mm3" };
        CallResult { text: text.into(), ..CallResult::default() }
    }
}

#[tokio::test(start_paused = true)]
async fn a_wrong_measure_brings_in_the_strong_model() {
    let script = |size: &str| Turn::says(format!("use expert {{\"program\":\"FreeCAD\"}} script <<\nimport Part\nPart.makeBox({size})\n>>\ndone \"The box is ready\""));
    let s = stage_with(mail(), vec![Turn::says("help expert"), script("10, 20, 31"), script("10, 20, 30")], vec![Arc::new(Expert)]);
    s.ask("make a box of 10 by 20 by 30 millimetres").await;
    let told = &s.told()[2];
    assert!(told.contains("RESULT expert: WRONG: volume 6200 mm3") && told.starts_with("BEFORE: ") && told.contains("10 by 20 by 30"), "{told}");
    assert_eq!(s.opened.lock().unwrap().last().unwrap().model, "claude-opus-5-6");
    assert!(s.face.has("DONE The box is ready"));
}

#[tokio::test(start_paused = true)]
async fn a_helper_thinks_while_the_quick_model_works() {
    // The helper is asked first, and its plan comes with the second message.
    let slow = Turn { wait_ms: 100, ..Turn::says("press \"Attach\"") };
    let s = stage_with(mail(), vec![Turn::says("1. attach\n2. check the size"), slow, Turn::says("done \"Ready\"")], Vec::new());
    *s.mind.helper.lock().unwrap() = Some(Lane { model: "claude-opus-5-6".into(), effort: Effort::High, fast: false });
    s.ask("prepare the big report").await;
    let plans = s.told().iter().filter(|t| t.contains("PLAN from the stronger model: ")).count();
    assert_eq!((plans, s.told().len()), (1, 3), "{:#?}", s.told());
}

#[tokio::test(start_paused = true)]
async fn a_long_conversation_is_replaced_by_a_short_one() {
    // The pretend provider says how long the conversation has become.
    let long = |text: &str| Turn { usage: Usage { input: 25_000, ..Usage::default() }, ..Turn::says(text) };
    let s = stage_with(mail(), vec![long("set \"To\" \"Maya\""), Turn::says("done \"Ready\"")], Vec::new());
    s.ask("write to Maya with everything we know").await;
    let told = &s.told()[1];
    assert!(told.starts_with("BEFORE: The user said so far:\n- write to Maya with everything we know"), "{told}");
    assert!(told.contains("set edit \"To\" -> ok") && told.contains("SCREEN front window"), "the whole list again: {told}");
    assert_eq!(s.opened.lock().unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_rule_for_a_time_of_day_fires_once_a_day() {
    let s = stage(mail(), &["always when at 18:01 do press \"Attach\""]);
    s.ask("attach something every day at 18:01").await;
    s.wait(3600 * 1000).await;
    assert_eq!(s.done().len(), 1);
    s.wait(24 * 3600 * 1000).await;
    assert_eq!(s.done().len(), 2);
}

/// Steps that repeat or fail all night must not fill the next message.
#[tokio::test(start_paused = true)]
async fn what_happens_again_and_again_is_told_once() {
    let s = stage(mail(), &["always when after 1s do press \"Nowhere\"", "done \"x\""]);
    s.ask("keep pressing it").await;
    s.wait(600_000).await;
    s.ask("how is it going with that").await;
    let told = &s.told()[1];
    assert_eq!(told.matches("FAILED: press").count(), 1, "{told}");
    let shown = s.face.log().iter().filter(|l| l.contains("A rule did not work")).count();
    assert!(shown <= 3, "{shown} times");

    let s = stage(mail(), &["until window \"Never\" do key down\ndone \"x\"", "done \"x\""]);
    s.desk.on_key("down", |scene| scene.items[5].name.push('.'));
    s.say("go down until it is there");
    s.wait(20_000).await;
    s.say("stop");
    s.wait(100).await;
    s.ask("how far did you get with it").await;
    let told = &s.told()[1];
    assert!(told.matches("key down").count() <= 2 && told.contains("(x"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_ends_a_question_and_is_said_once() {
    // A question: over with the answer, and the model is not asked again.
    let s = stage(mail(), &["say \"399.5\"", "say \"399.5\""]);
    s.ask("what is 17 percent of 2350? just the number").await;
    assert_eq!((s.told().len(), s.face.log().iter().filter(|l| l.contains("399.5")).count()), (1, 1), "{:?}", s.face.log());
    // A wish that is answered with words, and then the model talks about itself.
    let s = stage(mail(), &["say \"There is no plan on this PC.\"", "Nothing new was asked, so I am done.", "press \"Attach\""]);
    s.ask("attach the plan").await;
    assert!(s.done().is_empty() && s.told().len() == 2, "{:?}", s.told());
    // A promise is no answer.
    let s = stage(mail(), &["say \"One moment.\"", "press \"Attach\"\ndone \"Ready\""]);
    s.ask("what does attach do here").await;
    assert_eq!(s.done(), ["press Attach"]);
}

#[tokio::test(start_paused = true)]
async fn a_circle_goes_when_the_page_below_it_does() {
    let s = stage(mail(), &["circle 5 \"This one\"\ndone \"Marked\"", "done \"Here\""]);
    let count = |s: &Stage, what: &str| s.face.log().iter().filter(|l| l.contains(what)).count();
    s.ask("which one is for files").await;
    s.wait(2000).await;
    assert_eq!((count(&s, "Unmark"), count(&s, "note is Away")), (1, 0), "it is still there to be read: {:?}", s.face.log());
    s.desk.change(|scene| {
        scene.window.as_mut().unwrap().title = "Seats".into();
        scene.items.clear();
    });
    s.ask("what is this page").await;
    // Hidden while the page is another one, and gone as soon as something new is said.
    assert_eq!((count(&s, "Unmark"), count(&s, "note is Away")), (2, 1), "{:?}", s.face.log());
}

#[tokio::test(start_paused = true)]
async fn a_form_and_a_banner_ask_for_nothing_in_the_middle_of_a_task() {
    let page = window("chrome", "Order summary", vec![field(1, "Mobile", ""), item(2, Kind::Button, "Submit"), item(3, Kind::Button, "Accept all")]);
    let s = stage(page, &["press \"Accept all\"\nset \"Mobile\" \"9000000000\"\npress \"Submit\"\ndone \"Handed in\""]);
    s.ask("my number is 9000000000, fill it in and quickly submit").await;
    assert!(s.face.cards.lock().unwrap().is_empty(), "{:?}", s.face.log());
    assert_eq!(s.done().iter().filter(|l| l.starts_with("press")).count(), 2, "{:?}", s.done());
}
