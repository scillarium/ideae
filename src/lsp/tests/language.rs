use super::language_for;
use std::path::Path;

#[test]
fn a_template_is_read_as_what_it_stands_for() {
    let of = |name: &str| language_for(Path::new(name));
    assert_eq!(of("phpunit.xml.dist"), "xml");
    assert_eq!(of("behat.yml.dist"), "yaml");
    assert_eq!(of("phpstan.neon.dist"), "yaml");
    assert_eq!(of("config.json.example"), "json");
    assert_eq!(of(".env.example"), "properties");
    assert_eq!(of("composer.lock"), "json");
    assert_eq!(of("notes.dist"), "text");
    assert_eq!(of("App.csproj"), "xml");
    assert_eq!(of("Gemfile"), "ruby");
    assert_eq!(of(".zshrc"), "bash");
    assert_eq!(of("main.tf"), "hcl");
    assert_eq!(super::extension_of(Path::new("/a/phpunit.xml.dist")), "xml");
    assert_eq!(super::extension_of(Path::new("/a/Makefile")), "");
    // A name whose end is not a whole character there.
    assert_eq!(super::template_of("Отчёт для клиента"), "Отчёт для клиента");
    assert_eq!(of("примечание.md"), "markdown");
    assert_eq!(of("настройки.json.example"), "json");
}
