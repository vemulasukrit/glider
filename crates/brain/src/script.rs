//! Runs a small program that the model has written, in the script engine that is part of Windows (`chakra.dll`). It
//! has no files, no network and no other programs: the only way out is one function, and what that may do is decided
//! by [`crate::looper`]. Building programs from text is switched off, so words on the screen stay words.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{PCSTR, s, w};

type Js = *mut c_void;
type Native = unsafe extern "system" fn(Js, bool, *const Js, u16, *mut c_void) -> Js;

/// What the program asks for, and where the answer goes: `{"ok": ...}` or `{"err": "..."}`.
pub type Call = (Value, SyncSender<Value>);

/// Everything the program may use, in words the model knows. All of it ends in `__call`.
const TOOLS: &str = "\
var __c=function(d,a){var r=JSON.parse(__call(JSON.stringify({do:d,a:a})));if(r.err!==undefined)throw new Error(r.err);return r.ok};\
var act=function(l){return __c('act',[String(l)])},see=function(){return __c('see',[])},pic=function(x,y,w,h,c,r){return __c('pic',[x,y,w,h,c||1,r||1])},\
read=function(x,y,w,h){return __c('read',[x,y,w,h]).map(function(l){return l.text}).join('\\n')},lines=function(x,y,w,h){return __c('read',[x,y,w,h])},\
still=function(ms){return __c('still',[ms===undefined?1000:ms])},wait=function(ms){return __c('wait',[ms||0])},say=function(t){return __c('say',[String(t)])},\
near=function(a,b){var d=0;for(var i=0;i<6;i+=2)d=Math.max(d,Math.abs(parseInt(a.substr(i,2),16)-parseInt(b.substr(i,2),16)));return d},\
until=function(f,ms){var t=Date.now();for(;;){var v=f();if(v)return v;if(Date.now()-t>(ms||3000))return false;wait(20)}};\
var console={log:say};";

const OK: u32 = 0;
/// No other thread for the engine, it may be stopped from outside, and no program from text.
const RULES: u32 = 0x1 | 0x2 | 0x10 | STEPS;
/// On ARM a sum that the engine has turned into machine code did not end when it was stopped, on GitHub's build machine.
/// There it is only read step by step: slower, but Esc has to work.
const STEPS: u32 = if cfg!(target_arch = "aarch64") { 0x8 } else { 0 };
const MEMORY: usize = 512 << 20;
const STACK: usize = 8 << 20;

macro_rules! engine {
    ($($field:ident: $name:literal ($($arg:ty),*);)*) => {
        struct Engine { $($field: unsafe extern "system" fn($($arg),*) -> u32,)* }
        impl Engine {
            fn load() -> Option<Engine> {
                // SAFETY: only from the folder of Windows itself, and the types are those of its header `jsrt.h`.
                unsafe {
                    let library = LoadLibraryExW(w!("chakra.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                    let of = |name: PCSTR| GetProcAddress(library, name);
                    Some(Engine { $($field: std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn($($arg),*) -> u32>(of(s!($name))?),)* })
                }
            }
        }
    };
}

engine! {
    create: "JsCreateRuntime" (u32, *const c_void, *mut Js);
    dispose: "JsDisposeRuntime" (Js);
    limit: "JsSetRuntimeMemoryLimit" (Js, usize);
    disable: "JsDisableRuntimeExecution" (Js);
    context: "JsCreateContext" (Js, *mut Js);
    enter: "JsSetCurrentContext" (Js);
    run: "JsRunScript" (*const u16, usize, *const u16, *mut Js);
    global: "JsGetGlobalObject" (*mut Js);
    id: "JsGetPropertyIdFromName" (*const u16, *mut Js);
    get: "JsGetProperty" (Js, Js, *mut Js);
    set: "JsSetProperty" (Js, Js, Js, bool);
    function: "JsCreateFunction" (Native, *mut c_void, *mut Js);
    exception: "JsGetAndClearException" (*mut Js);
    to_string: "JsConvertValueToString" (Js, *mut Js);
    read: "JsStringToPointer" (Js, *mut *const u16, *mut usize);
    write: "JsPointerToString" (*const u16, usize, *mut Js);
}

fn engine() -> Option<&'static Engine> {
    static ENGINE: OnceLock<Option<Engine>> = OnceLock::new();
    ENGINE.get_or_init(Engine::load).as_ref()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Stops the program from another thread, also in the middle of a sum.
#[derive(Clone, Default)]
pub struct Grip(Arc<Mutex<(usize, bool)>>);

impl Grip {
    pub fn stop(&self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.1 = true;
        if held.0 != 0 && let Some(e) = engine() {
            // SAFETY: the runtime lives as long as its number stands here, and this call is made for other threads.
            unsafe { (e.disable)(held.0 as Js) };
        }
    }
}

/// Runs the program to its end and gives what it returned. Blocks: for a thread of its own.
pub fn run(program: &str, calls: UnboundedSender<Call>, grip: &Grip) -> Result<Value, String> {
    let (program, grip) = (program.to_string(), grip.clone());
    let work = move || go(&program, &calls, &grip);
    let thread = std::thread::Builder::new().name("glider loop".into()).stack_size(STACK).spawn(work).map_err(|e| e.to_string())?;
    thread.join().unwrap_or_else(|_| Err("the loop broke down".into()))
}

fn go(program: &str, calls: &UnboundedSender<Call>, grip: &Grip) -> Result<Value, String> {
    let e = engine().ok_or("loops do not run on this PC, do the steps one by one")?;
    // SAFETY: everything below stays on this thread, as the engine wants it. Its values are only held here on the stack,
    // where the engine finds them, and `calls` outlives the runtime.
    unsafe {
        let mut runtime = null_mut();
        if (e.create)(RULES, null(), &mut runtime) != OK {
            return Err("the engine for loops did not start".into());
        }
        (e.limit)(runtime, MEMORY);
        let is_stopped = {
            let mut held = grip.0.lock().unwrap_or_else(PoisonError::into_inner);
            held.0 = runtime as usize;
            held.1
        };
        let mut context = null_mut();
        let result = if is_stopped || (e.context)(runtime, &mut context) != OK || (e.enter)(context) != OK { Err("stopped".into()) } else { e.work(program, calls) };
        (e.enter)(null_mut());
        let was_stopped = {
            let mut held = grip.0.lock().unwrap_or_else(PoisonError::into_inner);
            held.0 = 0;
            held.1
        };
        (e.dispose)(runtime);
        // Between two of its steps the engine names a stop in another way than in the middle of one.
        if was_stopped && result.is_err() { Err("stopped".into()) } else { result }
    }
}

impl Engine {
    unsafe fn work(&self, program: &str, calls: &UnboundedSender<Call>) -> Result<Value, String> {
        unsafe {
            let (mut global, mut function) = (null_mut(), null_mut());
            (self.global)(&mut global);
            (self.function)(called, calls as *const _ as *mut c_void, &mut function);
            (self.set)(global, self.name("__call"), function, true);
            self.evaluate(TOOLS)?;
            // Written for newer engines, but it means the same.
            let program = program.replace("catch{", "catch(_){").replace("catch {", "catch (_) {");
            let text = self.evaluate(&format!("(function(){{\n{program}\n;}})()"))?;
            // Whatever it gives back becomes plain data.
            (self.set)(global, self.name("__result"), text, true);
            let mut text = null_mut();
            let json = wide("(function(r){return r===undefined?'null':String(JSON.stringify(r))})(__result)");
            if (self.run)(json.as_ptr(), 0, wide("").as_ptr(), &mut text) != OK {
                return Ok(Value::Null);
            }
            Ok(serde_json::from_str(&self.text(text)).unwrap_or(Value::Null))
        }
    }

    unsafe fn evaluate(&self, program: &str) -> Result<Js, String> {
        let mut result = null_mut();
        // SAFETY: both texts end with a zero and live until the call is over.
        match unsafe { (self.run)(wide(program).as_ptr(), 0, wide("loop").as_ptr(), &mut result) } {
            OK => Ok(result),
            code => Err(unsafe { self.trouble(code) }),
        }
    }

    unsafe fn name(&self, name: &str) -> Js {
        let mut id = null_mut();
        unsafe { (self.id)(wide(name).as_ptr(), &mut id) };
        id
    }

    unsafe fn text(&self, value: Js) -> String {
        let (mut as_text, mut letters, mut length) = (null_mut(), null(), 0);
        unsafe {
            if value.is_null() || (self.to_string)(value, &mut as_text) != OK || (self.read)(as_text, &mut letters, &mut length) != OK || letters.is_null() {
                return String::new();
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(letters, length))
        }
    }

    /// What went wrong, and in which line of the model's own program.
    unsafe fn trouble(&self, code: u32) -> String {
        const SPELLING: u32 = 0x30002;
        const STOPPED: u32 = 0x30003;
        if code == STOPPED {
            return "stopped".into();
        }
        unsafe {
            let mut error = null_mut();
            if (self.exception)(&mut error) != OK {
                return format!("the engine for loops gave up ({code:#x})");
            }
            let of = |name: &str| {
                let mut value = null_mut();
                if (self.get)(error, self.name(name), &mut value) == OK { self.text(value) } else { String::new() }
            };
            let what = Some(of("message")).filter(|m| !m.is_empty() && m != "undefined").unwrap_or_else(|| self.text(error));
            // The first line is ours, and so are the tools, which are all in one line. The engine counts from 0 where it
            // cannot read the program, and from 1 elsewhere.
            let line = match code {
                SPELLING => of("line").parse::<usize>().ok(),
                _ => of("stack").split("(loop:").skip(1).filter_map(|t| t.split(':').next()?.parse::<usize>().ok()).find(|n| *n > 1).map(|n| n - 1),
            };
            let place = line.filter(|n| *n > 0).map(|n| format!(" (line {n})")).unwrap_or_default();
            let hint = if code == SPELLING { ". Only plain JavaScript of 2017: no ?. ?? {...x} or async" } else { "" };
            format!("{what}{place}{hint}")
        }
    }
}

/// The one door of the program.
unsafe extern "system" fn called(_: Js, _: bool, arguments: *const Js, count: u16, state: *mut c_void) -> Js {
    let Some(e) = engine() else { return null_mut() };
    // SAFETY: `state` is the sender that `go` holds while the runtime lives, and there are `count` arguments.
    unsafe {
        let calls = &*(state as *const UnboundedSender<Call>);
        let ask = if count > 1 { e.text(*arguments.add(1)) } else { String::new() };
        let answer = serde_json::from_str(&ask).ok().and_then(|ask: Value| {
            let (back, answer) = sync_channel(1);
            calls.send((ask, back)).ok()?;
            answer.recv().ok()
        });
        let text: Vec<u16> = answer.unwrap_or_else(|| json!({"err": "stopped"})).to_string().encode_utf16().collect();
        let mut result = null_mut();
        (e.write)(text.as_ptr(), text.len(), &mut result);
        result
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    /// Answers every call with the words it was asked with.
    fn try_it(program: &str) -> Result<Value, String> {
        let (calls, mut asked) = unbounded_channel::<Call>();
        std::thread::spawn(move || {
            while let Some((ask, back)) = asked.blocking_recv() {
                let answer = if ask["a"][0] == "bad" { json!({"err": "there is no \"bad\" here"}) } else { json!({"ok": ask["a"][0]}) };
                _ = back.send(answer);
            }
        });
        run(program, calls, &Grip::default())
    }

    #[test]
    fn it_runs_what_the_model_writes() {
        assert_eq!(try_it("let n=0; for (const x of [1,2,3]) n+=x; return {n, said: act('key up')}"), Ok(json!({"n": 6, "said": "key up"})));
        assert_eq!(try_it("say('é ü हिन्दी')"), Ok(Value::Null));
        assert_eq!(try_it("return near('ff0000','fa0010')"), Ok(json!(16)));
        assert_eq!(try_it("try { act('bad') } catch { return 'caught' }"), Ok(json!("caught")));
        assert_eq!(try_it("let k=0; return until(()=>++k>3)"), Ok(json!(true)));
    }

    #[test]
    fn a_mistake_is_told_with_its_line() {
        assert_eq!(try_it("let a = 1;\nact('bad');").unwrap_err(), "there is no \"bad\" here (line 2)");
        let wrong = try_it("let a = 1;\nlet b = a?.c;").unwrap_err();
        assert!(wrong.contains("(line 2)") && wrong.contains("2017"), "{wrong}");
        assert!(try_it("return nothing.at").unwrap_err().contains("nothing"));
    }

    #[test]
    fn it_reaches_nothing_but_its_own_tools() {
        let seen = try_it("return [typeof ActiveXObject, typeof WScript, typeof XMLHttpRequest, typeof fetch, typeof require, typeof process, typeof window].join()").unwrap();
        assert_eq!(seen, json!(vec!["undefined"; 7].join(",")));
        for text in ["return eval('1+1')", "return new Function('return 1')()", "return (function(){}).constructor('return 1')()"] {
            assert!(try_it(text).is_err(), "{text}");
        }
    }

    #[test]
    fn it_can_be_stopped_in_the_middle_of_a_sum() {
        let (grip, calls) = (Grip::default(), unbounded_channel().0);
        let its = grip.clone();
        let thread = std::thread::spawn(move || run("for(;;){}", calls, &its));
        std::thread::sleep(Duration::from_millis(300));
        let began = Instant::now();
        grip.stop();
        assert_eq!(thread.join().unwrap(), Err("stopped".into()));
        // Without the stop it would run for ever. A busy build machine may need some seconds.
        assert!(began.elapsed() < Duration::from_secs(30));
        grip.stop();
    }

    #[test]
    fn a_stop_while_it_starts_is_a_stop_too() {
        // From before the engine is there until the program runs.
        for n in 0..120 {
            let (grip, calls) = (Grip::default(), unbounded_channel().0);
            let its = grip.clone();
            let thread = std::thread::spawn(move || run("for(;;){}", calls, &its));
            std::thread::sleep(Duration::from_micros(n * 50));
            grip.stop();
            assert_eq!(thread.join().unwrap(), Err("stopped".into()), "after {} us", n * 50);
        }
    }
}
