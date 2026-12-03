//! Pure `CodeLabel` builders for completions and symbols (Phase 5, A2+A3).
//!
//! All logic here takes plain values so it can be unit-tested off-editor;
//! host trait callbacks in `lib.rs` only adapt `Completion`/`Symbol`.
//!
//! FSAC facts (ionide/FsAutoComplete, main, inspected):
//! - Initial `textDocument/completion` items set only `Label`, `Kind`,
//!   `InsertText`, `SortText`, `FilterText`, `Data`. No `Detail`, no
//!   `LabelDetails` (`createCompletionItem`,
//!   `AdaptiveFSharpLspServer.fs`). The label may already carry a suffix,
//!   e.g. `Ceiling (open System.Math)` when a namespace must be opened.
//! - `completionItem/resolve` sets `Detail` only:
//!   * `HelpText.Full` -> `Detail = Some si` where `si` is
//!     `TipFormatter.formatCompletionItemTip`, i.e. the tooltip header
//!     (`MainDescription.Text`), e.g. (FSAC `CompletionTests.fs`)
//!     `property Async.CancellationToken: Async<System.Threading.CancellationToken> with get`
//!     for label `CancellationToken`. It is a full signature, not prefixed
//!     by the plain label.
//!   * `HelpText.Simple` (keywords/directives) -> `Detail = Some symbolName`,
//!     i.e. the keyword name itself, so `detail == label` occurs in practice.
//! - FSAC never sets `LabelDetails` anywhere (only its test client
//!   advertises `LabelDetailsSupport`). The `label_details` fallback below
//!   is therefore for future/other servers, designed from the Zed
//!   `Completion` fields alone.
//!
//! Conservative rule (plan decision 5): return `None` whenever the result
//! is not strictly better than Zed's default label. `filter_range` always
//! covers exactly the label bytes (byte ranges, so non-ASCII labels use
//! `str::len`, which is a byte count).

use zed_extension_api::lsp::{Completion, Symbol, SymbolKind};
use zed_extension_api::{CodeLabel, CodeLabelSpan, Range};

/// Borrowed view of `CompletionLabelDetails` (not re-exported by the API
/// crate, so the pure builder takes this instead).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LabelDetails<'a> {
    pub detail: Option<&'a str>,
    pub description: Option<&'a str>,
}

fn code_label(code: String, label_len_bytes: usize) -> CodeLabel {
    let total = u32::try_from(code.len()).unwrap_or(u32::MAX);
    let filter_end = u32::try_from(label_len_bytes).unwrap_or(u32::MAX);
    CodeLabel {
        spans: vec![CodeLabelSpan::code_range(Range {
            start: 0,
            end: total,
        })],
        filter_range: Range {
            start: 0,
            end: filter_end,
        },
        code,
    }
}

/// Pick the suffix candidate: `detail` first, then
/// `label_details.detail`, then `label_details.description`.
/// Empty/whitespace-only values count as absent.
fn suffix_candidate<'a>(
    detail: Option<&'a str>,
    label_details: Option<LabelDetails<'a>>,
) -> Option<&'a str> {
    let usable = |s: Option<&'a str>| s.map(str::trim).filter(|s| !s.is_empty());
    usable(detail)
        .or_else(|| usable(label_details.and_then(|d| d.detail)))
        .or_else(|| usable(label_details.and_then(|d| d.description)))
}

/// Pure completion label builder.
///
/// Displayed text is `label` plus the detail suffix. Returns `None` when
/// there is no usable suffix, when the suffix equals the label, or when
/// the label already contains the suffix.
pub fn build_completion_label(
    label: &str,
    detail: Option<&str>,
    label_details: Option<LabelDetails<'_>>,
) -> Option<CodeLabel> {
    if label.is_empty() {
        return None;
    }
    let suffix = suffix_candidate(detail, label_details)?;

    // e.g. FSAC keyword resolve: detail is the name itself.
    if suffix == label {
        return None;
    }
    // Already carried by the label, e.g. `Ceiling (open System.Math)`.
    if label.contains(suffix) {
        return None;
    }

    let code = if let Some(rest) = suffix.strip_prefix(label) {
        // Detail already starts with the label: it is label + suffix.
        // Keep it verbatim so no bytes are duplicated or lost.
        if rest.trim().is_empty() {
            return None;
        }
        suffix.to_string()
    } else {
        format!("{label} {suffix}")
    };

    Some(code_label(code, label.len()))
}

/// Pure symbol label builder.
///
/// The API gives A3 only `{ kind, name }` (FSAC sends the plain
/// `LogicalName`), so the only strictly-better reformatting available is
/// marking callables: `Method`/`Function`/`Constructor` names gain a
/// trailing `()`. Every other kind returns `None`, as do names that
/// already contain `(` (signatures, `(+)` operators) and empty names.
pub fn build_symbol_label(kind: &SymbolKind, name: &str) -> Option<CodeLabel> {
    if name.is_empty() || name.contains('(') {
        return None;
    }
    match kind {
        SymbolKind::Method | SymbolKind::Function | SymbolKind::Constructor => {
            Some(code_label(format!("{name}()"), name.len()))
        }
        _ => None,
    }
}

/// Adapt a Zed `Symbol` to [`build_symbol_label`].
pub fn symbol_label(symbol: &Symbol) -> Option<CodeLabel> {
    build_symbol_label(&symbol.kind, &symbol.name)
}

/// Adapt a Zed `Completion` to [`build_completion_label`].
pub fn completion_label(completion: &Completion) -> Option<CodeLabel> {
    let label_details = completion
        .label_details
        .as_ref()
        .map(|details| LabelDetails {
            detail: details.detail.as_deref(),
            description: details.description.as_deref(),
        });
    build_completion_label(
        &completion.label,
        completion.detail.as_deref(),
        label_details,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zed_extension_api::lsp::{CompletionKind, Symbol};

    fn completion(label: &str, detail: Option<&str>) -> Completion {
        Completion {
            label: label.to_string(),
            label_details: None,
            detail: detail.map(str::to_string),
            kind: Some(CompletionKind::Method),
            insert_text_format: None,
        }
    }

    #[test]
    fn no_detail_completion_returns_none() {
        assert!(completion_label(&completion("map", None)).is_none());
        assert!(build_completion_label("map", None, None).is_none());
        assert!(build_completion_label("map", Some("  "), None).is_none());
        assert!(build_completion_label("", Some("val x: int"), None).is_none());
    }

    #[test]
    fn detail_present_adds_suffix_and_filter_covers_label() {
        // Real FSAC resolve shape: label `CancellationToken`, detail is the
        // full signature header (CompletionTests.fs).
        let label = completion_label(&completion(
            "CancellationToken",
            Some("property Async.CancellationToken: Async<System.Threading.CancellationToken> with get"),
        ))
        .unwrap();
        assert_eq!(
            label.code,
            "CancellationToken property Async.CancellationToken: Async<System.Threading.CancellationToken> with get"
        );
        assert_eq!(label.filter_range.start, 0);
        assert_eq!(
            label.filter_range.end as usize,
            "CancellationToken".len(),
            "filter_range must cover exactly the label bytes"
        );
        assert_eq!(label.spans.len(), 1);
        match &label.spans[0] {
            CodeLabelSpan::CodeRange(range) => {
                assert_eq!(range.start, 0);
                assert_eq!(range.end as usize, label.code.len());
            }
            other => panic!("expected a single code-range span, got {other:?}"),
        }
    }

    #[test]
    fn detail_equal_to_label_returns_none() {
        // FSAC keyword resolve sets Detail to the keyword name itself.
        assert!(completion_label(&completion("match", Some("match"))).is_none());
        assert!(build_completion_label("match", Some(" match "), None).is_none());
    }

    #[test]
    fn detail_already_prefixed_by_label_is_kept_verbatim() {
        let label = build_completion_label("foo", Some("foo: int -> string"), None).unwrap();
        assert_eq!(label.code, "foo: int -> string");
        assert_eq!(label.filter_range.end as usize, "foo".len());
    }

    #[test]
    fn suffix_already_in_label_returns_none() {
        assert!(build_completion_label(
            "Ceiling (open System.Math)",
            Some("(open System.Math)"),
            None
        )
        .is_none());
    }

    #[test]
    fn label_details_used_when_detail_absent() {
        let label = build_completion_label(
            "map",
            None,
            Some(LabelDetails {
                detail: Some("('a -> 'b) -> 'a list -> 'b list"),
                description: None,
            }),
        )
        .unwrap();
        assert_eq!(label.code, "map ('a -> 'b) -> 'a list -> 'b list");
        assert_eq!(label.filter_range.end as usize, "map".len());

        // description is the last-resort fallback.
        let label = build_completion_label(
            "map",
            None,
            Some(LabelDetails {
                detail: None,
                description: Some("List.map"),
            }),
        )
        .unwrap();
        assert_eq!(label.code, "map List.map");

        // Explicit detail wins over label_details.
        let label = build_completion_label(
            "map",
            Some("val map: int"),
            Some(LabelDetails {
                detail: Some("ignored"),
                description: Some("ignored"),
            }),
        )
        .unwrap();
        assert_eq!(label.code, "map val map: int");
    }

    #[test]
    fn non_ascii_label_ranges_are_byte_correct() {
        // `λ` is 2 bytes, `é` is 2 bytes: label is 5 chars but 7 bytes.
        let name = "λéabc";
        assert_eq!(name.chars().count(), 5);
        assert_eq!(name.len(), 7);
        let label = build_completion_label(name, Some("val x: int"), None).unwrap();
        assert_eq!(label.code, "λéabc val x: int");
        assert_eq!(label.filter_range.start, 0);
        assert_eq!(
            label.filter_range.end, 7,
            "filter end must be a byte offset"
        );
        match &label.spans[0] {
            CodeLabelSpan::CodeRange(range) => {
                assert_eq!(range.end as usize, label.code.len());
            }
            other => panic!("expected code-range span, got {other:?}"),
        }
        // The filter range slices exactly the label in the displayed text.
        assert_eq!(
            &label.code[label.filter_range.start as usize..label.filter_range.end as usize],
            name
        );
    }

    #[test]
    fn symbol_none_cases() {
        // Kinds where `code == name` adds nothing.
        for kind in [
            SymbolKind::Variable,
            SymbolKind::Class,
            SymbolKind::Module,
            SymbolKind::Property,
            SymbolKind::Field,
            SymbolKind::Constant,
            SymbolKind::EnumMember,
            SymbolKind::Other(99),
        ] {
            assert!(
                build_symbol_label(&kind, "thing").is_none(),
                "{kind:?} must return None"
            );
        }
        // Callable kinds still bail when there is nothing to reformat.
        assert!(build_symbol_label(&SymbolKind::Method, "").is_none());
        assert!(build_symbol_label(&SymbolKind::Method, "foo(x: int)").is_none());
        assert!(build_symbol_label(&SymbolKind::Operator, "(+)").is_none());
        // Wrapper agrees.
        assert!(symbol_label(&Symbol {
            kind: SymbolKind::Variable,
            name: "count".to_string(),
        })
        .is_none());
    }

    #[test]
    fn symbol_callable_is_formatted() {
        let label = symbol_label(&Symbol {
            kind: SymbolKind::Function,
            name: "compute".to_string(),
        })
        .unwrap();
        assert_eq!(label.code, "compute()");
        assert_eq!(label.filter_range.start, 0);
        assert_eq!(label.filter_range.end as usize, "compute".len());
        match &label.spans[0] {
            CodeLabelSpan::CodeRange(range) => {
                assert_eq!(range.end as usize, "compute()".len());
            }
            other => panic!("expected code-range span, got {other:?}"),
        }

        // Non-ASCII callable name: filter end is the byte length.
        let label = build_symbol_label(&SymbolKind::Method, "λé").unwrap();
        assert_eq!(label.code, "λé()");
        assert_eq!(label.filter_range.end, 4);
    }
}
