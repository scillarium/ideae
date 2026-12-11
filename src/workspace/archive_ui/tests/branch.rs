#[test]
fn a_restored_task_is_offered_the_branch_it_had() {
    let meta = |title: &str, branch: &str| crate::archive::Meta { title: title.into(), branch: branch.into(), ..Default::default() };
    // Renamed by its agent: that name, not one made again from a title in another language.
    assert_eq!(super::restored_branch(&meta("DEV-26674 Маскирование пароля", "DEV-26674_maskBasicAuthPassword"), crate::naming::DEFAULT_TEMPLATE), "DEV-26674_maskBasicAuthPassword");
    assert_eq!(super::restored_branch(&meta("DEV-1 Fix login", ""), crate::naming::DEFAULT_TEMPLATE), "DEV-1_fixLogin", "none known: from the title");
    assert_eq!(super::restored_branch(&meta("DEV-1 Fix login", "(detached)"), crate::naming::DEFAULT_TEMPLATE), "DEV-1_fixLogin");
}
