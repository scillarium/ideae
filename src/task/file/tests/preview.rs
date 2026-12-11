use gpui_kit::{ImageSource, Resource, SharedUri};

#[test]
fn a_preview_s_picture_is_beside_the_file_unless_it_has_a_scheme() {
    let dir = std::path::Path::new("/repo");
    let of = |link: &str| super::super::preview::preview_image(dir, &SharedUri::from(link.to_string()));
    assert!(matches!(of("docs/images/a.png?raw=1"), ImageSource::Resource(Resource::Path(p)) if p.as_ref() == std::path::Path::new("/repo/docs/images/a.png")));
    assert!(matches!(of("https://example.com/a.png"), ImageSource::Resource(Resource::Uri(_))));
}
