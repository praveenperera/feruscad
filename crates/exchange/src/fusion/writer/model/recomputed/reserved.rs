//! A reserved source name and its collision with another input after renaming.

use super::*;

#[test]
fn equations_follow_renamed_parameters() {
    let model = part(
        with_height(of("floor") + of("floor_value")),
        vec![],
        vec![("floor", mm(4.)), ("floor_value", of("floor") * 2.)],
    );
    let recipe = written(&model);
    let own = recipe.named(recipe.parameter("floor").unwrap()).name();
    assert_eq!(own, "floor_value_2");
    let other = recipe.parameter("floor_value").unwrap();
    assert_eq!(recipe.equation(other), "floor_value_2 * 2");
    assert_same("reserved", &model, "floor", &[4., 7.]);
}
