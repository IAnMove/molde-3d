use super::*;
use std::time::Duration;

struct Screen {
    ctx: Context,
    app: App,
    frame: u32,
}
impl Screen {
    fn new() -> Self {
        let ctx = Context::default();
        let mut app = App::new(&ctx, None, None);
        let job = app.job.take().unwrap();
        let Message::Loaded(src, trials, p, method) = job
            .rx
            .recv_timeout(Duration::from_secs(60))
            .unwrap()
            .unwrap()
        else {
            panic!()
        };
        app.src = Some(src);
        app.params = p;
        app.method = method;
        app.set_results(trials);
        let mut s = Self { ctx, app, frame: 0 };
        s.input(vec![]);
        s.input(vec![]);
        s
    }
    fn input(&mut self, events: Vec<Event>) {
        self.frame += 1;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440., 940.))),
            time: Some(self.frame as f64 / 30.),
            events,
            ..Default::default()
        };
        let _ = self.ctx.run(raw, |ctx| self.app.layout(ctx));
    }
    fn mouse(&mut self, x: f32, y: f32, pressed: bool) {
        let pos = pos2(x, y);
        self.input(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
    fn click(&mut self, x: f32, y: f32) {
        self.input(vec![Event::PointerMoved(pos2(x, y))]);
        self.mouse(x, y, true);
        self.mouse(x, y, false);
        self.input(vec![]);
    }
    fn orbit(&mut self) {
        self.mouse(213., 315., true);
        self.input(vec![Event::PointerMoved(pos2(237., 349.))]);
        self.mouse(237., 349., false);
        self.input(vec![]);
    }
}

#[test]
fn desktop_controls_are_wired() {
    let mut s = Screen::new();
    assert_eq!(s.app.trials.len(), 2);
    let initial = s.app.camera[0];
    s.orbit();
    assert_ne!(s.app.camera[0], initial);
    assert_eq!(s.app.camera[0], s.app.camera[1]);
    s.click(913., 89.);
    assert!(!s.app.linked);
    s.orbit();
    assert_ne!(s.app.camera[0], s.app.camera[1]);
    s.click(1048., 89.);
    assert_eq!(s.app.camera, [initial; 2]);
    s.click(336., 90.);
    assert_eq!(s.app.mode, Mode::Heat);
    s.click(1085., 90.);
    assert!(s.app.menu.is_some_and(|(m, _)| m == Menu::View));
    s.click(989., 275.);
    assert!(s.app.camera[0].focus.is_some());
    assert_eq!(s.app.camera[0], s.app.camera[1]);
    s.click(1048., 89.);
    assert!(s.app.camera[0].focus.is_none());
    s.click(290., 877.);
    assert_eq!(s.app.selected, 1);
    s.click(260., 844.);
    assert_eq!(s.app.selected, 0);
    s.click(1228., 241.);
    assert_ne!(s.app.params.budget, 1200);
    s.click(1395., 505.);
    assert!(!s.app.match_qem);
    s.click(1240., 162.);
    assert!(s.app.menu.is_some_and(|(m, _)| m == Menu::Method));
    s.click(1240., 205.);
    assert_eq!(s.app.method, Method::Mold);
    s.click(1240., 162.);
    s.click(1240., 242.);
    assert_eq!(s.app.method, Method::Charts);
    s.click(1190., 583.);
    assert!(s.app.job.is_some());
    let job = s.app.job.take().unwrap();
    let Message::Trials(trials) = job
        .rx
        .recv_timeout(Duration::from_secs(60))
        .unwrap()
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(trials.len(), 1);
    assert_eq!(trials[0].report.method, Some(Method::Charts));
}
