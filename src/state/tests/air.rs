use super::*;

/// Air's room beside a grip: 4 at first, kept within its range.
#[test]
fn the_room_beside_a_grip_is_in_its_range() {
    assert_eq!(serde_json::from_str::<Settings>("{}").unwrap().grip_room, 4);
    let mut set: Settings = serde_json::from_str(r#"{"grip_room":40}"#).unwrap();
    set.normalize();
    assert_eq!(set.grip_room, GRIP_ROOM.1);
}
