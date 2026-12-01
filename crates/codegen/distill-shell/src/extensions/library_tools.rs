//! Specs only: offer these exclusively when a same-host authorized node handler is installed.
//! Forward arguments to node library::chat_adapter::local_tools::execute, not HTTP URLs chosen
//! by the model. Never substitute the owner-facing detail route (it includes private notes).
use distill_sampling_types::ToolSpec;
use serde_json::json;

pub(super) fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "library_search".into(),
            description: Some("Search this account's local library metadata by title, author, DOI or arXiv ID. Read-only; does not search externally, save papers, or return notes/chat text.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["query"],"properties":{
                "query":{"type":"string","maxLength":512},"limit":{"type":"integer","minimum":1,"maximum":6,"default":6},
                "savedOnly":{"type":"boolean","default":false},"cursor":{"type":"string","maxLength":512}
            }}),
        },
        ToolSpec {
            name: "library_get_paper".into(),
            description: Some("Get bounded local library metadata using a paperId from library_search. Does not read the paper body, PDF, private notes or related chat contents. Saving requires owner confirmation in the UI.".into()),
            parameters: json!({"type":"object","additionalProperties":false,"required":["paperId"],"properties":{
                "paperId":{"type":"string","minLength":1,"maxLength":512}
            }}),
        },
    ]
}
