use rustman_core::checks::{Check, Checks, Extractor, Op, Subject, VariableScope};

use crate::message::{CheckEdit, ExtractEdit};

pub(super) fn add_check(checks: &mut Checks) {
    checks
        .rules
        .push(Check::new(Subject::Status, Op::Equals, "200"));
}

pub(super) fn add_extractor(checks: &mut Checks) {
    checks.extractors.push(Extractor::new(
        Subject::Json("$.".to_owned()),
        VariableScope::Environment,
        "",
    ));
}

pub(super) fn edit_check(checks: &mut Checks, id: &str, edit: CheckEdit) -> bool {
    let Some(index) = checks.rules.iter().position(|c| c.id == id) else {
        return false;
    };
    if matches!(edit, CheckEdit::Remove) {
        checks.rules.remove(index);
        return true;
    }
    let check = &mut checks.rules[index];
    let before = check.clone();
    edit_rule(check, edit);
    *check != before
}

pub(super) fn edit_rule(check: &mut Check, edit: CheckEdit) {
    match edit {
        CheckEdit::Toggle => check.enabled = !check.enabled,
        CheckEdit::Kind(kind) => check.subject = check.subject.with_kind(&kind),
        CheckEdit::Arg(arg) => check.subject = check.subject.with_argument(arg),
        CheckEdit::Op(op) => check.op = op,
        CheckEdit::Expected(expected) => check.expected = expected,
        CheckEdit::Remove => {}
    }
}

pub(super) fn edit_extractor(checks: &mut Checks, id: &str, edit: ExtractEdit) -> bool {
    let Some(index) = checks.extractors.iter().position(|e| e.id == id) else {
        return false;
    };
    if matches!(edit, ExtractEdit::Remove) {
        checks.extractors.remove(index);
        return true;
    }
    let extractor = &mut checks.extractors[index];
    let before = extractor.clone();
    match edit {
        ExtractEdit::Toggle => extractor.enabled = !extractor.enabled,
        ExtractEdit::Kind(kind) => extractor.from = extractor.from.with_kind(&kind),
        ExtractEdit::Arg(arg) => extractor.from = extractor.from.with_argument(arg),
        ExtractEdit::Scope(scope) => extractor.scope = scope,
        ExtractEdit::Name(name) => extractor.name = name,
        ExtractEdit::Remove => {}
    }
    *extractor != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_added_edited_toggled_and_removed() {
        let mut checks = Checks::default();
        add_check(&mut checks);
        let id = checks.rules[0].id.clone();
        assert!(edit_check(
            &mut checks,
            &id,
            CheckEdit::Kind("JSON path".into())
        ));
        assert!(edit_check(&mut checks, &id, CheckEdit::Arg("$.id".into())));
        assert!(edit_check(&mut checks, &id, CheckEdit::Op(Op::Exists)));
        assert!(edit_check(
            &mut checks,
            &id,
            CheckEdit::Expected("x".into())
        ));
        assert_eq!(checks.rules[0].subject, Subject::Json("$.id".into()));
        assert_eq!(checks.rules[0].op, Op::Exists);
        assert!(edit_check(&mut checks, &id, CheckEdit::Toggle));
        assert!(!checks.rules[0].enabled);
        assert!(!edit_check(&mut checks, &id, CheckEdit::Op(Op::Exists)));
        assert!(!edit_check(&mut checks, "other", CheckEdit::Toggle));
        assert!(edit_check(&mut checks, &id, CheckEdit::Remove));
        assert!(checks.rules.is_empty());
    }

    #[test]
    fn switching_the_kind_keeps_the_typed_argument() {
        let mut checks = Checks::default();
        add_check(&mut checks);
        let id = checks.rules[0].id.clone();
        edit_check(&mut checks, &id, CheckEdit::Kind("Header".into()));
        edit_check(&mut checks, &id, CheckEdit::Arg("x-id".into()));
        edit_check(&mut checks, &id, CheckEdit::Kind("JSON path".into()));
        assert_eq!(checks.rules[0].subject, Subject::Json("x-id".into()));
        edit_check(&mut checks, &id, CheckEdit::Kind("Status".into()));
        assert_eq!(checks.rules[0].subject, Subject::Status);
        assert!(!edit_check(
            &mut checks,
            &id,
            CheckEdit::Arg("ignored".into())
        ));
    }

    #[test]
    fn an_extractor_is_added_edited_and_removed() {
        let mut checks = Checks::default();
        add_extractor(&mut checks);
        let id = checks.extractors[0].id.clone();
        assert!(edit_extractor(
            &mut checks,
            &id,
            ExtractEdit::Arg("$.token".into())
        ));
        assert!(edit_extractor(
            &mut checks,
            &id,
            ExtractEdit::Name("token".into())
        ));
        assert!(edit_extractor(
            &mut checks,
            &id,
            ExtractEdit::Scope(VariableScope::Global)
        ));
        assert!(edit_extractor(
            &mut checks,
            &id,
            ExtractEdit::Kind("Header".into())
        ));
        assert_eq!(checks.extractors[0].from, Subject::Header("$.token".into()));
        assert_eq!(checks.extractors[0].scope, VariableScope::Global);
        assert!(edit_extractor(&mut checks, &id, ExtractEdit::Toggle));
        assert!(!edit_extractor(&mut checks, "none", ExtractEdit::Toggle));
        assert!(edit_extractor(&mut checks, &id, ExtractEdit::Remove));
        assert!(checks.extractors.is_empty());
    }
}
