use super::*;

fn reverse(origin: Instant) -> Shuttle {
    Shuttle { speed: -2, origin, first: 11, target: 11, segment: Segment::Waiting,
        previous: None, next_open: origin }
}

#[test]
fn reverse_wraps_both_marks_and_manual_seek_retires_the_clock() {
    assert_eq!(next_speed(1, 1), 2);
    assert_eq!(next_speed(-8, -1), -8);
    assert_eq!(next_speed(-4, 1), 1);
    let origin = Instant::now();
    let shuttle = reverse(origin);
    let range = Interval { first: 10, last: 13 };
    let now = origin + Duration::from_millis(50);
    assert_eq!(shuttle.position(now, 20., range, true), (13, false));
    assert_eq!(shuttle.position(now, 20., range, false), (10, true));
    let mut ui = VideoState { shuttle: Some(shuttle), ..Default::default() };
    ui.seek(12);
    assert!(ui.shuttle.is_none());
    assert_eq!(ui.playback.requested_start(), Some(12));
}

#[test]
fn speed_change_keeps_the_opening_strip_and_displayed_player() {
    let origin = Instant::now();
    let mut shuttle = reverse(origin);
    shuttle.segment = Segment::Opening(14);
    shuttle.previous = Some(Playback::default());
    shuttle.next_open = origin + Duration::from_millis(200);
    let now = origin + Duration::from_millis(100);
    let range = Interval { first: 0, last: 30 };
    shuttle.rebase(now, 7, range, -4);
    assert_eq!(shuttle.position(now, 20., range, false), (7, false));
    assert_eq!(shuttle.position(now + Duration::from_millis(50), 20., range, false), (3, false));
    assert!(matches!(shuttle.segment, Segment::Opening(14)));
    assert_eq!(shuttle.target, 11);
    assert!(shuttle.previous.is_some());
    assert!(shuttle.next_open > now);

    let mut ui = VideoState { cursor: 7, shuttle: Some(shuttle), ..Default::default() };
    ui.playback.thirds = true;
    ui.leave_shuttle();
    assert!(ui.shuttle.is_none());
    assert_eq!(ui.playback.requested_start(), Some(7));
    assert!(ui.playback.thirds);
}

#[test]
fn changing_or_clearing_a_loop_starts_from_the_visible_frame_after_wraps() {
    let origin = Instant::now();
    let mut shuttle = reverse(origin);
    let now = origin + Duration::from_millis(500);
    let (cursor, _) = shuttle.position(now, 20., Interval { first: 10, last: 13 }, true);
    assert_eq!(cursor, 11);
    let shorter = Interval { first: 10, last: 12 };
    shuttle.rebase(now, cursor, shorter, shuttle.speed);
    assert_eq!(shuttle.position(now, 20., shorter, true), (11, false));
    let later = now + Duration::from_millis(50);
    assert_eq!(shuttle.position(later, 20., shorter, true), (12, false));
    let full = Interval { first: 0, last: 40 };
    shuttle.rebase(later, 12, full, shuttle.speed);
    assert_eq!(shuttle.position(later, 20., full, false), (12, false));
    shuttle.rebase(later, 30, shorter, -2);
    assert_eq!(shuttle.position(later, 20., shorter, true), (12, false));
    shuttle.rebase(later, 30, shorter, 2);
    assert_eq!(shuttle.position(later, 20., shorter, true), (10, false));
}
