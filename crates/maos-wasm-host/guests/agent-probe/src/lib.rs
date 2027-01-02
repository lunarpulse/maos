//! Scripted `spirit-agent` guest for the model-import tests (Story 38.8).
//!
//! Input is UTF-8 in TaskAssign.goal, one command per line:
//! - `to SPIRIT`: address the report to this Spirit;
//! - `infer ID PROVIDER MODEL MAX TEXT...`: one user message; reports `infer ok IN OUT TEXT` or `infer err CASE`;
//! - `tool ID NAME JSON...`: reports `tool ok IS_ERROR CONTENT` or `tool err CASE`.
//!
//! Output is one TelemetryEvent (`event-type = lifecycle.probe`, what the shared test root reads). Before Ready both
//! imports must answer `stopped` and leave no record.
wit_bindgen::generate!({ path: "../../../../wit/spirit.wit", world: "spirit-agent" });

use maos::spirit::frames::{FrameAddress, FrameKind, FramePayload, TelemetryEventBody};
use maos::spirit::inference::{self, ChatMessage, ChatRole, InferError, InferRequest, ModelRef};
use maos::spirit::tool_call::{self, ToolError, ToolRequest};

struct AgentProbe;

fn infer(id: &str, provider: &str, model: &str, max: u32, text: &str) -> String {
    let result = inference::infer(&InferRequest {
        request_id: id.into(),
        model: ModelRef {
            provider: provider.into(),
            model: model.into(),
        },
        messages: vec![ChatMessage {
            role: ChatRole::User,
            content: text.into(),
        }],
        max_output_tokens: max,
    });
    match result {
        Ok(answer) => format!(
            "infer ok {} {} {}",
            answer.input_tokens, answer.output_tokens, answer.text
        ),
        Err(error) => format!("infer err {error:?}"),
    }
}

fn tool(id: &str, name: &str, arguments: &str) -> String {
    let result = tool_call::call(&ToolRequest {
        request_id: id.into(),
        tool: name.into(),
        arguments: arguments.into(),
    });
    match result {
        Ok(answer) => format!("tool ok {} {}", answer.is_error, answer.content),
        Err(error) => format!("tool err {error:?}"),
    }
}

impl Guest for AgentProbe {
    fn handle_frame(mut frame: IacFrame) -> Result<Vec<IacFrame>, Halt> {
        let script = match &frame.payload {
            FramePayload::TaskAssign(body) => body.goal.clone(),
            _ => return Ok(Vec::new()),
        };
        let mut report = Vec::new();
        for line in script.lines().filter(|line| !line.trim().is_empty()) {
            let words: Vec<&str> = line.splitn(6, ' ').collect();
            match words.as_slice() {
                ["to", id] => {
                    frame.to = vec![FrameAddress {
                        spirit_id: (*id).into(),
                        host_id: None,
                        role: None,
                    }];
                }
                ["infer", id, provider, model, max, text] => {
                    report.push(infer(id, provider, model, max.parse().unwrap_or(0), text));
                }
                ["tool", id, name, ..] => {
                    let arguments = line.splitn(4, ' ').nth(3).unwrap_or("");
                    report.push(tool(id, name, arguments));
                }
                _ => report.push("script err".into()),
            }
        }
        frame.kind = FrameKind::TelemetryEvent;
        frame.payload = FramePayload::TelemetryEvent(TelemetryEventBody {
            event_type: "lifecycle.probe".into(),
            data: report.join("\n"),
        });
        Ok(vec![frame])
    }

    fn on_start() -> Result<(), Halt> {
        let request = InferRequest {
            request_id: "early".into(),
            model: ModelRef {
                provider: "stub".into(),
                model: "m".into(),
            },
            messages: Vec::new(),
            max_output_tokens: 1,
        };
        assert!(matches!(
            inference::infer(&request),
            Err(InferError::Stopped)
        ));
        let call = ToolRequest {
            request_id: "early".into(),
            tool: "echo".into(),
            arguments: "{}".into(),
        };
        assert!(matches!(tool_call::call(&call), Err(ToolError::Stopped)));
        Ok(())
    }

    fn on_shutdown() {}
}

export!(AgentProbe);
