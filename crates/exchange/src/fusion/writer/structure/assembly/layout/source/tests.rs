//! A mistake in the text of the layouts is an error with its line

use super::*;

#[test]
fn a_mistake_in_the_layouts_is_found() {
    for (text, wanted) in [
        ("  z1", "line 1 continues nothing"),
        ("thing a", "line 1 is no statement"),
        ("kind a G 0 component", "does not tell what a a holds"),
        ("kind a G 0 nowhere z1", "nowhere is no place"),
        ("kind a G x component z1", "line 1 has no version"),
        (
            "kind a G 0 design\nkind b G 0 design",
            "line 2 has a kind for the second time",
        ),
        ("set a = b", "line 1 is wrong: no kind b"),
        ("kind a G 0 design ref(b)", "line 1 is wrong: no kind b"),
        ("kind a G 0 design ref(@b)", "line 1 is wrong: no set @b"),
        ("kind a G 0 design ref()", "a field names no kind"),
        ("kind a G 0 design n(u32", "a field is not complete"),
        ("kind a G 0 design u32)", "a bracket closes nothing"),
        ("kind a G 0 design :b", "line 1 is wrong: no fields :b"),
        ("kind a G 0 design raw", "raw is no field"),
        ("kind a G 0 design x=flag", "code cannot ask for x"),
        ("kind a G 0 design x=u32*2", "x is not one field"),
        ("kind a G 0 design props(x)", "x has no field"),
    ] {
        let error = Layouts::parse(text).map(|_| ()).unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(wanted), "{text:?} gives {error:?}");
    }
}

#[test]
fn sets_may_use_kinds_and_sets_before_them() -> Result<()> {
    let text = "// two\nset a = one\nset b = @a two\ndef c = u32 z3 // and more\n\
        kind one G 0 design\nkind two H 3 component\n  x=ref?(@b)\n  :c";
    let layouts = Layouts::parse(text)?;
    let [one, two] = [("G", 0), ("H", 3)].map(|own| layouts.kinds[&own]);
    let own = layouts.of(two);
    ensure!((own.name, own.place) == ("two", Place::Component));
    let [Field { label, form }, word, zeros] = own.fields.as_slice() else {
        bail!("{} fields", own.fields.len());
    };
    ensure!(*label == Some("x"));
    ensure!(matches!(form, Form::Reference { to, is_optional: true } if *to == [one, two].into()));
    ensure!(matches!(
        (&word.form, &zeros.form),
        (Form::Word, Form::Zeros(3))
    ));
    Ok(())
}
