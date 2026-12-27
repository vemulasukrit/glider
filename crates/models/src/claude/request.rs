//! Builds what is sent to Claude.
//!
//! The provider keeps the beginning of a conversation in a cache and charges a tenth for
//! it, but only as long as every byte of that beginning stays the same. So tools and
//! system prompt are fixed when the conversation starts, the history only ever grows, and
//! the marks that say "keep this" are the only thing that moves.

use anthropic::Nullable;
use anthropic::types::beta::AnthropicBeta;
use anthropic::types::beta::messages::{
    BetaAdvisorTool20260301, BetaAllowedCaller, BetaBase64ImageSourceMediaType, BetaCacheControl,
    BetaComputerToolset20260801, BetaContentBlockParam, BetaEffortLevel, BetaImageBlockParam, BetaMessageContentParam,
    BetaMessageParam, BetaOutputConfig, BetaTextBlockParam, BetaThinkingConfigAdaptive, BetaThinkingConfigParam,
    BetaThinkingDisplayMode, BetaTool, BetaToolInputSchema, BetaToolResultBlockParam,
    BetaToolResultBlockParamContentItem, BetaToolUnion, BetaWebFetchTool20260318, BetaWebSearchTool20260318,
    MessageCreateParams, MessageCreateSystem,
};
use glider_core::{CallResult, Effort, Picture, Setup, Tool};

use super::kinds::{Kind, Thinking, may_advise};
use crate::inbox::{Extra, Mail, Shows};
use crate::screen_tool;
use crate::view::View;

/// The name of the built-in computer tool. Every result of it has to repeat this name.
pub const TOOLSET: &str = "computer";

/// What the later actions of one answer get when an earlier one failed. The model was
/// trained on exactly these words.
const NOT_EXECUTED: &str = "Not executed: an earlier computer action in this turn failed.";

/// Marks on the newest messages, besides the one after tools and system prompt. The API
/// allows four in all.
const MOVING_MARKS: usize = 3;

/// The adviser may be asked this often per request, with answers of this length.
const ADVICE: (i64, i64) = (2, 2048);

/// Room for one answer when the caller names none.
const USUAL_ROOM: u32 = 8_000;

/// Parts of a request that Glider can do without. Some accounts are not allowed to use
/// one of them, and then it is better to go on without it than to fail.
#[derive(Clone, Debug, PartialEq)]
pub struct Extras {
    /// Short notes about what the model is thinking.
    pub titles: bool,
    pub web: bool,
    pub adviser: Option<String>,
}

impl Extras {
    pub fn wanted(setup: &Setup, kind: &Kind) -> Extras {
        // Only long thinking needs a status line, and without one the answer starts sooner.
        let long = !matches!(setup.effort, Effort::Quick | Effort::Low);
        Extras {
            titles: long && kind.thinking != Thinking::Never,
            web: setup.web,
            adviser: setup.adviser.clone().filter(|a| may_advise(&setup.model, a)),
        }
    }

    /// Leaves out the part that the API complained about. `None` if the complaint was
    /// about something else.
    pub fn without(&self, complaint: &str, model: &str) -> Option<Extras> {
        let words = complaint.to_lowercase();
        let about = |names: &[&str]| names.iter().any(|n| words.contains(n));
        if let Some(adviser) = &self.adviser
            && about(&["advisor", adviser.as_str(), "retention"])
        {
            // Opus 5.6 needs an account that keeps data for 30 days. Opus 5.5 does not.
            let next = "claude-opus-5-5";
            let fallback = adviser == "claude-opus-5-6" && may_advise(model, next);
            return Some(Extras { adviser: fallback.then(|| next.to_owned()), ..self.clone() });
        }
        if self.web && about(&["web search", "web_search", "web fetch", "web_fetch"]) {
            return Some(Extras { web: false, ..self.clone() });
        }
        if self.titles && about(&["titles", "display", "hipaa"]) {
            return Some(Extras { titles: false, ..self.clone() });
        }
        None
    }
}

/// The request without any messages yet.
pub fn first(setup: &Setup, kind: &Kind, extras: &Extras, most_output: u32) -> MessageCreateParams {
    let room = if setup.max_output == 0 { USUAL_ROOM } else { setup.max_output };
    let mut params = MessageCreateParams::new(setup.model.as_str(), Vec::new(), i64::from(room.min(most_output)));
    if !setup.system.trim().is_empty() {
        // Tools come before the system prompt, so this one mark covers both.
        let system = BetaTextBlockParam::new(setup.system.as_str()).cache_control(BetaCacheControl::ephemeral());
        params.system = Some(MessageCreateSystem::Blocks(vec![system]));
    }
    let tools = tools(setup, kind, extras);
    params.tools = (!tools.is_empty()).then_some(tools);
    params.thinking = thinking(setup.effort, kind.thinking, extras.titles);
    params.output_config = kind.effort.then(|| BetaOutputConfig::new().effort(effort(setup.effort)));
    let mut betas = Vec::new();
    if extras.adviser.is_some() {
        betas.push(AnthropicBeta::AdvisorTool2026_03_01);
    }
    if extras.titles {
        betas.push(AnthropicBeta::ThinkingDisplayTitles2026_12_01);
    }
    params.betas = (!betas.is_empty()).then_some(betas);
    params
}

fn tools(setup: &Setup, kind: &Kind, extras: &Extras) -> Vec<BetaToolUnion> {
    let mut tools = Vec::new();
    if setup.screen {
        tools.push(if kind.computer { BetaComputerToolset20260801::new().into() } else { own(&screen_tool::tool()) });
    }
    tools.extend(setup.tools.iter().map(own));
    if extras.web {
        // Called directly, the web tools need no code to run first, which is quicker.
        let direct = || vec![BetaAllowedCaller::Direct];
        tools.push(BetaWebSearchTool20260318::new().max_uses(5).allowed_callers(direct()).into());
        tools.push(
            BetaWebFetchTool20260318::new().max_uses(5).max_content_tokens(12_000).allowed_callers(direct()).into(),
        );
    }
    if let Some(adviser) = &extras.adviser {
        tools.push(BetaAdvisorTool20260301::new(adviser.as_str()).max_uses(ADVICE.0).max_tokens(ADVICE.1).into());
    }
    tools
}

/// Eager streaming sends a tool's input as it is written, without the API checking it
/// first. That is quicker, and the input is checked here anyway.
fn own(tool: &Tool) -> BetaToolUnion {
    let schema = BetaToolInputSchema::from_raw(tool.schema.clone());
    BetaTool::new(tool.name.as_str(), schema).description(tool.about.clone()).eager_input_streaming(true).into()
}

fn thinking(effort: Effort, kind: Thinking, titles: bool) -> Option<BetaThinkingConfigParam> {
    if titles {
        return Some(BetaThinkingConfigAdaptive::new().display(BetaThinkingDisplayMode::Titles).into());
    }
    match (effort, kind) {
        (Effort::Quick, Thinking::Optional) => Some(BetaThinkingConfigParam::disabled()),
        (Effort::Quick, Thinking::BetweenTools) => Some(BetaThinkingConfigParam::between_tools()),
        (Effort::Low | Effort::Medium | Effort::High | Effort::Extra | Effort::Max, Thinking::OnRequest) => Some(BetaThinkingConfigParam::adaptive()),
        _ => None,
    }
}

fn effort(effort: Effort) -> BetaEffortLevel {
    match effort {
        Effort::Quick | Effort::Low => BetaEffortLevel::Low,
        Effort::Medium => BetaEffortLevel::Medium,
        Effort::High => BetaEffortLevel::High,
        Effort::Extra => BetaEffortLevel::XHigh,
        Effort::Max => BetaEffortLevel::Max,
    }
}

/// Turns the mail into one message: the results in the order of their calls, then
/// everything else. `view` learns which pictures the model sees.
///
/// With `only_results`, nothing but results goes in, because the API refuses anything else
/// while one of its own tools is still at work.
pub fn message(mail: &Mail, only_results: bool, view: &mut View) -> Option<BetaMessageParam> {
    let mut blocks: Vec<BetaContentBlockParam> = Vec::new();
    let mut pictures: Vec<&Picture> = Vec::new();
    let mut failed = false;
    for (call, result) in &mail.results {
        let skipped = call.built_in && result.failed && failed;
        failed |= call.built_in && result.failed;
        blocks.push(answer(result, call.built_in, skipped).into());
        let Some(picture) = &result.picture else { continue };
        if result.failed {
            // A failed result may only hold words, so its picture follows on its own.
            pictures.push(picture);
        }
        if !(result.failed && only_results) {
            match call.shows {
                Shows::Everything => view.show(picture),
                Shows::Unknown => view.glance(picture),
                Shows::Part => {}
            }
        }
    }
    if !only_results {
        blocks.extend(pictures.into_iter().map(|p| image(p).into()));
        for extra in &mail.extras {
            blocks.push(match extra {
                Extra::Text(words) => BetaContentBlockParam::text(words.as_str()),
                Extra::Picture(p) => {
                    view.glance(p);
                    image(p).into()
                }
            });
        }
    }
    (!blocks.is_empty()).then(|| BetaMessageParam::user(blocks))
}

fn answer(result: &CallResult, built_in: bool, skipped: bool) -> BetaToolResultBlockParam {
    let words = match result.text.trim() {
        _ if skipped => NOT_EXECUTED,
        "" if result.failed => "It did not work.",
        "" if result.picture.is_none() => "Done.",
        words => words,
    };
    let mut block = BetaToolResultBlockParam::new(result.id.as_str());
    if built_in {
        block = block.toolset_name(TOOLSET.to_owned());
    }
    match &result.picture {
        Some(picture) if !result.failed => {
            if !words.is_empty() {
                block = block.add_block(BetaToolResultBlockParamContentItem::text(words));
            }
            block.add_block(image(picture))
        }
        _ => {
            block.content = Some(words.into());
            if result.failed { block.is_error(true) } else { block }
        }
    }
}

fn image(picture: &Picture) -> BetaImageBlockParam {
    let kind = match picture.mime {
        "image/png" => BetaBase64ImageSourceMediaType::Png,
        _ => BetaBase64ImageSourceMediaType::Jpeg,
    };
    BetaImageBlockParam::from_bytes(&picture.bytes, kind)
}

/// Moves the cache marks to the newest messages from the user's side. Each request then
/// finds what the one before it stored, and stores only what is new.
pub fn mark(messages: &mut [BetaMessageParam]) {
    let mut left = MOVING_MARKS;
    for message in messages.iter_mut().rev() {
        let BetaMessageParam::User(user) = message else { continue };
        let BetaMessageContentParam::Blocks(blocks) = &mut user.content else { continue };
        let Some(last) = blocks.last_mut() else { continue };
        let mark = if left > 0 { Nullable::Some(BetaCacheControl::ephemeral()) } else { Nullable::Unset };
        left = left.saturating_sub(1);
        match last {
            BetaContentBlockParam::Text(b) => b.cache_control = mark,
            BetaContentBlockParam::Image(b) => b.cache_control = mark,
            BetaContentBlockParam::ToolResult(b) => b.cache_control = mark,
            _ => {}
        }
    }
}
