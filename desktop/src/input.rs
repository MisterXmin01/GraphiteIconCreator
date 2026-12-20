use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use winit::dpi::PhysicalPosition;
use winit::event::{ButtonSource, ElementState, FingerId, MouseButton, MouseScrollDelta, PointerKind, PointerSource, TabletToolData, TabletToolKind, WindowEvent};
use winit::keyboard::ModifiersState;

use crate::ui::{InputEvent, TouchPhase, MULTICLICK_ALLOWED_TRAVEL, MULTICLICK_TIMEOUT, PINCH_ZOOM_SPEED, SCROLL_LINE_HEIGHT, SCROLL_LINE_WIDTH, SCROLL_SPEED_X, SCROLL_SPEED_Y};
use crate::wrapper::messages::{EditorPointerState, InputMessage, Key, ModifierKeys, MouseKeys, ScrollDelta};

/// How far a lone finger on the canvas may move, in physical pixels, before it counts as drawing rather than the start of a two-finger gesture
const TOUCH_START_TRAVEL: f64 = 10.;
/// How long a lone finger on the canvas waits for a second finger before a slow drag starts drawing
const TOUCH_START_DELAY: Duration = Duration::from_millis(90);
/// How far a lone finger has to move, after the wait for a second finger, to start drawing rather than count as held still
const TOUCH_SLOW_TRAVEL: f64 = 4.;
/// How long a finger held still on the canvas takes to act as a right click, which ends a polyline or spline, or cancels
const TOUCH_LONG_PRESS: Duration = Duration::from_millis(500);

/// Whether the wheel message being handled was flagged with Control by the system without the key being down, which is how
/// Windows sends a precision touchpad's pinch. Set by the window's message handler just before winit turns it into a wheel event.
pub(crate) static WHEEL_WITH_CONTROL: AtomicBool = AtomicBool::new(false);

// Marks input event as observe-only, meaning it should not result in any input messages being send by the frontend.
// And should instead be ignored by frontend input processing and only be used to update the UI state (hover, cursor).
// TODO(Timon): Remove and find a less hacky solution
trait ObserveOnlyExt {
	fn observe_only(self) -> Self;
}
impl ObserveOnlyExt for crate::ui::InputEventBuilder {
	fn observe_only(self) -> Self {
		self.num_lock(true)
	}
}

pub(crate) struct InputState {
	start: Instant,
	viewport_info: Option<ViewportInfo>,
	direct_input: bool,
	modifiers: ModifiersState,
	pointer_position: PhysicalPosition<f64>,
	pointer_state: PointerState,
	click_tracker: ClickTracker,
	shake_tracker: ShakeTracker,
	touch: TouchState,
}

/// A finger that is down, and whether it landed on the interface or the canvas
#[derive(Clone, Copy)]
struct Finger {
	id: FingerId,
	position: PhysicalPosition<f64>,
	route: Route,
}

/// What the fingers on the canvas are doing
#[derive(Clone, Copy, Default)]
enum CanvasTouch {
	#[default]
	Idle,
	/// One finger is down, but it may still become a two-finger gesture
	Waiting { since: Instant, origin: PhysicalPosition<f64> },
	/// One finger is drawing, sent to the editor as the left mouse button
	Drawing,
	/// Two fingers pan and zoom the canvas
	Gesture { center: PhysicalPosition<f64>, spread: f64 },
	/// A gesture ended with a finger still down, which is ignored until it lifts so it does not draw by accident
	Ending,
}

#[derive(Default)]
struct TouchState {
	fingers: Vec<Finger>,
	canvas: CanvasTouch,
}

impl InputState {
	pub(crate) fn new() -> Self {
		Self {
			start: Instant::now(),
			viewport_info: None,
			direct_input: false,
			modifiers: ModifiersState::default(),
			pointer_position: PhysicalPosition::default(),
			pointer_state: PointerState::Hover { route: Route::Ui },
			click_tracker: ClickTracker::default(),
			shake_tracker: ShakeTracker::default(),
			touch: TouchState::default(),
		}
	}

	pub(crate) fn set_viewport_info(&mut self, x: f64, y: f64, width: f64, height: f64, scale: f64) {
		self.viewport_info = Some(ViewportInfo { x, y, width, height, scale });
	}

	pub(crate) fn set_direct_input(&mut self, enabled: bool) {
		self.direct_input = enabled;
	}

	pub(crate) fn lock_pointer(&mut self) {
		self.pointer_state = match self.pointer_state {
			PointerState::Hover { route } => PointerState::Locked {
				route,
				keys: MouseKeys::empty(),
				position: self.pointer_position,
			},
			PointerState::Stroke { route, keys } | PointerState::Locked { route, keys, .. } => PointerState::Locked {
				route,
				keys,
				position: self.pointer_position,
			},
		};
	}

	pub(crate) fn unlock_pointer(&mut self) -> Option<PhysicalPosition<f64>> {
		let PointerState::Locked {
			route: resume,
			keys,
			position: restore,
		} = self.pointer_state
		else {
			return None;
		};
		self.pointer_position = restore;
		self.pointer_state = match keys.is_empty() {
			true => PointerState::Hover { route: Route::Ui },
			false => PointerState::Stroke { route: resume, keys },
		};
		Some(restore)
	}

	pub(crate) fn pointer_locked(&self) -> bool {
		matches!(self.pointer_state, PointerState::Locked { .. })
	}

	pub(crate) fn modifiers(&self) -> ModifiersState {
		self.modifiers
	}

	pub(crate) fn process(&mut self, event: &WindowEvent, mut editor_callback: impl FnMut(InputMessage), mut ui_callback: impl FnMut(InputEvent)) {
		if self.process_touch(event, &mut editor_callback, &mut ui_callback) {
			return;
		}
		match event {
			WindowEvent::PointerMoved { position, source, .. } => {
				self.pointer_position = *position;

				let route = match self.pointer_state {
					PointerState::Hover { .. } => {
						let next = self.route(*position);
						self.pointer_state = PointerState::Hover { route: next };
						next
					}
					PointerState::Stroke { route, .. } => route,
					PointerState::Locked { keys, route: resume, .. } => match keys.is_empty() {
						true => Route::Ui,
						false => resume,
					},
				};
				match route {
					Route::Ui => ui_callback(InputEvent::pointer().position(*position).moved().modifiers(self.modifiers).build()),
					Route::Editor => {
						if !self.pointer_locked() {
							ui_callback(InputEvent::pointer().position(*position).moved().modifiers(self.modifiers).observe_only().build());
						}
						let editor_mouse_state = match source {
							PointerSource::TabletTool { kind, data } => self.tablet_pointer_state(kind, data),
							_ => self.pointer_state(),
						};
						let modifier_keys = self.modifier_keys();
						if self.shake_tracker.detect(*position, self.start.elapsed()) {
							editor_callback(InputMessage::PointerShake { editor_mouse_state, modifier_keys });
						}
						editor_callback(InputMessage::PointerMove { editor_mouse_state, modifier_keys });
					}
				}
			}
			WindowEvent::PointerEntered { position, .. } => {
				self.pointer_position = *position;
				ui_callback(InputEvent::pointer().position(*position).entered().modifiers(self.modifiers).build())
			}
			WindowEvent::PointerLeft { position: Some(position), .. } => {
				self.pointer_position = *position;
				ui_callback(InputEvent::pointer().position(*position).exited().modifiers(self.modifiers).build())
			}
			WindowEvent::PointerLeft { position: None, .. } => ui_callback(InputEvent::pointer().exited().modifiers(self.modifiers).build()),
			WindowEvent::PointerButton { state, button, position, .. } => {
				self.pointer_position = *position;

				let mouse_button = button.clone().mouse_button();
				let keys = match mouse_button {
					Some(MouseButton::Left) => MouseKeys::LEFT,
					Some(MouseButton::Right) => MouseKeys::RIGHT,
					Some(MouseButton::Middle) => MouseKeys::MIDDLE,
					Some(MouseButton::Back) => MouseKeys::BACK,
					Some(MouseButton::Forward) => MouseKeys::FORWARD,
					_ => MouseKeys::NONE,
				};

				let (pointer, route) = match self.pointer_state {
					PointerState::Hover { route } => match (state.is_pressed(), keys.is_empty()) {
						(true, false) => {
							let route = self.route(*position);
							(PointerState::Stroke { route, keys }, route)
						}
						(true, true) => (PointerState::Hover { route }, self.route(*position)),
						(false, _) => (PointerState::Hover { route }, route),
					},
					PointerState::Stroke { route, keys: mut held } => {
						match state.is_pressed() {
							true => held.insert(keys),
							false => held.remove(keys),
						}
						match held.is_empty() {
							true => (PointerState::Hover { route }, route),
							false => (PointerState::Stroke { route, keys: held }, route),
						}
					}
					PointerState::Locked { route, keys: mut held, position } => {
						let resume = if state.is_pressed() && held.is_empty() { Route::Ui } else { route };
						match state.is_pressed() {
							true => held.insert(keys),
							false => held.remove(keys),
						}
						(PointerState::Locked { route: resume, keys: held, position }, Route::Ui)
					}
				};
				self.pointer_state = pointer;

				let count = mouse_button.map_or(1, |button| self.click_tracker.input(*position, button, *state));

				let back_or_forward = matches!(mouse_button, Some(MouseButton::Back | MouseButton::Forward));
				let pointer = InputEvent::pointer().position(*position);
				let input = match state {
					ElementState::Pressed => pointer.pressed(button.clone(), count),
					ElementState::Released => pointer.released(button.clone(), count),
				}
				.modifiers(self.modifiers);
				if self.pointer_locked() || keys.is_empty() || !(back_or_forward || route == Route::Editor) {
					ui_callback(input.build());
					return;
				}
				if route == Route::Editor {
					ui_callback(input.observe_only().build());
				}

				let editor_mouse_state = match button {
					ButtonSource::TabletTool { kind, data, .. } => self.tablet_pointer_state(kind, data),
					_ => self.pointer_state(),
				};
				let modifier_keys = self.modifier_keys();
				match state {
					ElementState::Pressed => editor_callback(InputMessage::PointerDown { editor_mouse_state, modifier_keys }),
					ElementState::Released if count % 2 == 0 => {
						editor_callback(InputMessage::PointerUp { editor_mouse_state, modifier_keys });
						editor_callback(InputMessage::DoubleClick {
							editor_mouse_state: EditorPointerState {
								mouse_keys: keys,
								..editor_mouse_state
							},
							modifier_keys,
						});
					}
					ElementState::Released => editor_callback(InputMessage::PointerUp { editor_mouse_state, modifier_keys }),
				}
			}
			WindowEvent::MouseWheel { delta, .. } => {
				// A touchpad pinch zooms the canvas like Ctrl and the wheel
				let pinch = WHEEL_WITH_CONTROL.swap(false, Ordering::Relaxed) && !self.modifiers.control_key();
				if self.pointer_locked() || self.ui_captures(self.pointer_position) {
					let input = match delta {
						MouseScrollDelta::LineDelta(x, y) => InputEvent::pointer().scrolled_lines(f64::from(*x), f64::from(*y)),
						MouseScrollDelta::PixelDelta(position) => InputEvent::pointer().scrolled_pixels(position.x, position.y),
						_ => return,
					};
					ui_callback(input.modifiers(self.modifiers).build());
					return;
				}

				let (x, y) = match delta {
					MouseScrollDelta::LineDelta(x, y) => (f64::from(*x) * SCROLL_LINE_WIDTH, f64::from(*y) * SCROLL_LINE_HEIGHT),
					MouseScrollDelta::PixelDelta(position) => (position.x, position.y),
					_ => return,
				};

				let scroll_delta = ScrollDelta::new(-x * SCROLL_SPEED_X, -y * SCROLL_SPEED_Y, 0.);
				let modifier_keys = if pinch { self.modifier_keys() | ModifierKeys::CONTROL } else { self.modifier_keys() };

				editor_callback(InputMessage::WheelScroll {
					editor_mouse_state: EditorPointerState { scroll_delta, ..self.pointer_state() },
					modifier_keys,
				});
			}
			WindowEvent::PinchGesture { delta, .. } => {
				if self.pointer_locked() || self.ui_captures(self.pointer_position) || !delta.is_normal() {
					ui_callback(InputEvent::pointer().zoomed(*delta).modifiers(self.modifiers).build());
					return;
				}

				// TODO: This is a temporary solution to handle pinch gestures, we should handle pinch gestures editor-side instead.
				let scroll_delta = ScrollDelta::new(0., -delta * PINCH_ZOOM_SPEED, 0.);
				editor_callback(InputMessage::WheelScroll {
					editor_mouse_state: EditorPointerState { scroll_delta, ..self.pointer_state() },
					modifier_keys: self.modifier_keys() | ModifierKeys::CONTROL,
				});
			}
			WindowEvent::ModifiersChanged(modifiers) => {
				self.modifiers = modifiers.state();
			}
			WindowEvent::KeyboardInput { event, .. } => ui_callback(InputEvent::key(event).modifiers(self.modifiers).build()),
			_ => {}
		}
	}

	/// Handles fingers: on the interface they are passed on as touches, so panels scroll and buttons tap.
	/// On the canvas one finger draws like the left mouse button, and two fingers pan and pinch-zoom.
	/// Returns whether the event was a touch.
	fn process_touch(&mut self, event: &WindowEvent, editor_callback: &mut impl FnMut(InputMessage), ui_callback: &mut impl FnMut(InputEvent)) -> bool {
		match event {
			WindowEvent::PointerEntered { kind: PointerKind::Touch(_), .. } | WindowEvent::PointerLeft { kind: PointerKind::Touch(_), .. } => true,
			WindowEvent::PointerButton {
				state,
				position,
				button: ButtonSource::Touch { finger_id, .. },
				..
			} => {
				match state {
					ElementState::Pressed => self.finger_down(*finger_id, *position, editor_callback, ui_callback),
					ElementState::Released => self.finger_up(*finger_id, *position, editor_callback, ui_callback),
				}
				true
			}
			WindowEvent::PointerMoved {
				position,
				source: PointerSource::Touch { finger_id, .. },
				..
			} => {
				self.finger_move(*finger_id, *position, editor_callback, ui_callback);
				true
			}
			_ => false,
		}
	}

	fn finger_down(&mut self, id: FingerId, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage), ui_callback: &mut impl FnMut(InputEvent)) {
		self.touch.fingers.retain(|finger| finger.id != id);
		// A finger joining fingers already on the interface stays with them, so a panel can be scrolled with two fingers
		let route = if self.touch.fingers.iter().any(|finger| finger.route == Route::Ui) { Route::Ui } else { self.route(position) };
		self.touch.fingers.push(Finger { id, position, route });

		if route == Route::Ui {
			ui_callback(InputEvent::touch(touch_id(id), position, TouchPhase::Pressed).modifiers(self.modifiers).build());
			return;
		}

		let on_canvas = self.canvas_fingers();
		// The interface is told of the first finger on the canvas (as an observe-only click, like a mouse press there), so it can close
		// what a press elsewhere would close, like the on-screen keyboard, applying the field it was typing into
		if on_canvas.len() == 1 {
			ui_callback(InputEvent::pointer().position(position).pressed(MouseButton::Left, 1).modifiers(self.modifiers).observe_only().build());
			ui_callback(InputEvent::pointer().position(position).released(MouseButton::Left, 1).modifiers(self.modifiers).observe_only().build());
		}
		self.touch.canvas = match (self.touch.canvas, on_canvas.len()) {
			(_, 1) => CanvasTouch::Waiting { since: Instant::now(), origin: position },
			(CanvasTouch::Drawing, _) => {
				// The first finger had already started drawing, which the second finger turns into a gesture instead
				self.cancel_canvas_stroke(position, editor_callback);
				gesture_start(&on_canvas)
			}
			(CanvasTouch::Waiting { .. } | CanvasTouch::Idle | CanvasTouch::Ending, _) => gesture_start(&on_canvas),
			(gesture @ CanvasTouch::Gesture { .. }, _) => gesture,
		};
	}

	fn finger_move(&mut self, id: FingerId, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage), ui_callback: &mut impl FnMut(InputEvent)) {
		let Some(finger) = self.touch.fingers.iter_mut().find(|finger| finger.id == id) else { return };
		finger.position = position;
		if finger.route == Route::Ui {
			ui_callback(InputEvent::touch(touch_id(id), position, TouchPhase::Moved).modifiers(self.modifiers).build());
			return;
		}

		match self.touch.canvas {
			CanvasTouch::Waiting { since, origin } => {
				let travel = ((position.x - origin.x).powi(2) + (position.y - origin.y).powi(2)).sqrt();
				// A finger held still is left waiting, so it can become a long press
				if travel > TOUCH_START_TRAVEL || (since.elapsed() > TOUCH_START_DELAY && travel > TOUCH_SLOW_TRAVEL) {
					self.start_canvas_stroke(origin, editor_callback);
					self.send_canvas_move(position, MouseKeys::LEFT, editor_callback);
				}
			}
			CanvasTouch::Drawing => self.send_canvas_move(position, MouseKeys::LEFT, editor_callback),
			CanvasTouch::Gesture { center, spread } => {
				let on_canvas = self.canvas_fingers();
				let CanvasTouch::Gesture { center: new_center, spread: new_spread } = gesture_start(&on_canvas) else { return };
				let scale = self.scale();
				let zoom_ratio = if spread > 1. && new_spread > 1. { new_spread / spread } else { 1. };
				editor_callback(InputMessage::TouchGesture {
					center: (center.x / scale, center.y / scale).into(),
					pan: ((new_center.x - center.x) / scale, (new_center.y - center.y) / scale),
					zoom_ratio,
				});
				self.touch.canvas = CanvasTouch::Gesture { center: new_center, spread: new_spread };
			}
			CanvasTouch::Idle | CanvasTouch::Ending => {}
		}
	}

	fn finger_up(&mut self, id: FingerId, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage), ui_callback: &mut impl FnMut(InputEvent)) {
		let Some(index) = self.touch.fingers.iter().position(|finger| finger.id == id) else { return };
		let finger = self.touch.fingers.remove(index);
		if finger.route == Route::Ui {
			ui_callback(InputEvent::touch(touch_id(id), position, TouchPhase::Released).modifiers(self.modifiers).build());
			return;
		}

		let remaining = self.canvas_fingers();
		self.touch.canvas = match self.touch.canvas {
			CanvasTouch::Waiting { origin, .. } => {
				// A quick tap: press and release where the finger landed, so a wobble doesn't make it a small drag
				let _ = position;
				self.start_canvas_stroke(origin, editor_callback);
				self.end_canvas_stroke(origin, editor_callback);
				CanvasTouch::Idle
			}
			CanvasTouch::Drawing => {
				self.end_canvas_stroke(position, editor_callback);
				CanvasTouch::Idle
			}
			CanvasTouch::Gesture { .. } | CanvasTouch::Ending if remaining.len() >= 2 => gesture_start(&remaining),
			_ if remaining.is_empty() => CanvasTouch::Idle,
			_ => CanvasTouch::Ending,
		};
	}

	/// Called often while the app runs, so a finger held still on the canvas can turn into a right click without moving
	pub(crate) fn poll(&mut self, mut editor_callback: impl FnMut(InputMessage)) {
		let CanvasTouch::Waiting { since, origin } = self.touch.canvas else { return };
		if since.elapsed() < TOUCH_LONG_PRESS || self.canvas_fingers().len() != 1 {
			return;
		}
		self.send_canvas_move(origin, MouseKeys::empty(), &mut editor_callback);
		editor_callback(InputMessage::PointerDown {
			editor_mouse_state: self.finger_pointer_state(origin, MouseKeys::RIGHT),
			modifier_keys: self.modifier_keys(),
		});
		editor_callback(InputMessage::PointerUp {
			editor_mouse_state: self.finger_pointer_state(origin, MouseKeys::empty()),
			modifier_keys: self.modifier_keys(),
		});
		// The finger is let go of until it lifts, so it draws nothing after the right click
		self.touch.canvas = CanvasTouch::Ending;
	}

	fn canvas_fingers(&self) -> Vec<Finger> {
		self.touch.fingers.iter().filter(|finger| finger.route == Route::Editor).copied().collect()
	}

	fn finger_pointer_state(&self, position: PhysicalPosition<f64>, keys: MouseKeys) -> EditorPointerState {
		EditorPointerState {
			editor_position: (position.x / self.scale(), position.y / self.scale()).into(),
			mouse_keys: keys,
			time: Some(self.start.elapsed().as_secs_f64() * 1000.),
			..Default::default()
		}
	}

	fn send_canvas_move(&self, position: PhysicalPosition<f64>, keys: MouseKeys, editor_callback: &mut impl FnMut(InputMessage)) {
		editor_callback(InputMessage::PointerMove {
			editor_mouse_state: self.finger_pointer_state(position, keys),
			modifier_keys: self.modifier_keys(),
		});
	}

	fn start_canvas_stroke(&mut self, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage)) {
		self.send_canvas_move(position, MouseKeys::empty(), editor_callback);
		editor_callback(InputMessage::PointerDown {
			editor_mouse_state: self.finger_pointer_state(position, MouseKeys::LEFT),
			modifier_keys: self.modifier_keys(),
		});
		self.touch.canvas = CanvasTouch::Drawing;
	}

	fn end_canvas_stroke(&self, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage)) {
		editor_callback(InputMessage::PointerUp {
			editor_mouse_state: self.finger_pointer_state(position, MouseKeys::empty()),
			modifier_keys: self.modifier_keys(),
		});
	}

	/// Undoes what a finger had started drawing, as Escape does, then lets go of the button
	fn cancel_canvas_stroke(&self, position: PhysicalPosition<f64>, editor_callback: &mut impl FnMut(InputMessage)) {
		let time = Some(self.start.elapsed().as_secs_f64() * 1000.);
		let modifier_keys = self.modifier_keys();
		editor_callback(InputMessage::KeyDown {
			key: Key::Escape,
			key_repeat: false,
			modifier_keys,
			time,
		});
		editor_callback(InputMessage::KeyUp {
			key: Key::Escape,
			key_repeat: false,
			modifier_keys,
			time,
		});
		self.end_canvas_stroke(position, editor_callback);
	}

	fn scale(&self) -> f64 {
		self.viewport_info.as_ref().map_or(1., |info| info.scale)
	}

	fn ui_captures(&self, position: PhysicalPosition<f64>) -> bool {
		!self.direct_input || !self.viewport_info.as_ref().is_some_and(|info| info.contains(position))
	}

	fn route(&self, position: PhysicalPosition<f64>) -> Route {
		if self.ui_captures(position) { Route::Ui } else { Route::Editor }
	}

	fn pointer_keys(&self) -> MouseKeys {
		match self.pointer_state {
			PointerState::Hover { .. } => MouseKeys::empty(),
			PointerState::Stroke { keys, .. } | PointerState::Locked { keys, .. } => keys,
		}
	}

	fn pointer_state(&self) -> EditorPointerState {
		EditorPointerState {
			editor_position: (self.pointer_position.x / self.scale(), self.pointer_position.y / self.scale()).into(),
			mouse_keys: self.pointer_keys(),
			time: Some(self.start.elapsed().as_secs_f64() * 1000.),
			..Default::default()
		}
	}

	fn tablet_pointer_state(&self, kind: &TabletToolKind, data: &TabletToolData) -> EditorPointerState {
		EditorPointerState {
			pressure: data.force.map(|force| force.normalized(None)),
			tilt: data.clone().tilt().map(|tilt| (f64::from(tilt.x), f64::from(tilt.y)).into()),
			twist: data.twist.map(f64::from),
			wheel: data.tangential_force.map(f64::from),
			eraser: matches!(kind, TabletToolKind::Eraser),
			..self.pointer_state()
		}
	}

	fn modifier_keys(&self) -> ModifierKeys {
		let mut keys = ModifierKeys::empty();
		keys.set(ModifierKeys::SHIFT, self.modifiers.shift_key());
		keys.set(ModifierKeys::CONTROL, self.modifiers.control_key());
		keys.set(ModifierKeys::ALT, self.modifiers.alt_key());
		keys.set(ModifierKeys::META_OR_COMMAND, self.modifiers.meta_key());
		keys
	}
}

/// The midpoint and spread of the first two fingers on the canvas, as the start of a gesture
fn gesture_start(fingers: &[Finger]) -> CanvasTouch {
	let [first, second, ..] = fingers else { return CanvasTouch::Ending };
	let center = PhysicalPosition::new((first.position.x + second.position.x) / 2., (first.position.y + second.position.y) / 2.);
	let spread = ((first.position.x - second.position.x).powi(2) + (first.position.y - second.position.y).powi(2)).sqrt();
	CanvasTouch::Gesture { center, spread }
}

/// The page's id for a finger, which only needs to stay the same while the finger is down
fn touch_id(id: FingerId) -> i32 {
	(id.into_raw() % (i32::MAX as usize)) as i32
}

#[derive(Clone, Copy)]
enum PointerState {
	Hover { route: Route },
	Stroke { route: Route, keys: MouseKeys },
	Locked { route: Route, keys: MouseKeys, position: PhysicalPosition<f64> },
}

#[derive(Clone, Copy, PartialEq)]
enum Route {
	Ui,
	Editor,
}

struct ViewportInfo {
	x: f64,
	y: f64,
	width: f64,
	height: f64,
	scale: f64,
}

impl ViewportInfo {
	fn contains(&self, position: PhysicalPosition<f64>) -> bool {
		position.x >= self.x && position.y >= self.y && position.x <= self.x + self.width && position.y <= self.y + self.height
	}
}

#[derive(Default)]
struct ClickTracker {
	latest_press: Option<Press>,
}

struct Press {
	button: MouseButton,
	time: Instant,
	position: (i32, i32),
	count: u32,
	dragged: bool,
}

impl ClickTracker {
	fn input(&mut self, position: PhysicalPosition<f64>, button: MouseButton, state: ElementState) -> u32 {
		let now = Instant::now();
		let position = (position.x as i32, position.y as i32);
		let within_travel = |from: (i32, i32)| from.0.abs_diff(position.0) as usize <= MULTICLICK_ALLOWED_TRAVEL && from.1.abs_diff(position.1) as usize <= MULTICLICK_ALLOWED_TRAVEL;

		match state {
			ElementState::Pressed => {
				let count = match &self.latest_press {
					Some(previous) if previous.button == button && !previous.dragged && now.saturating_duration_since(previous.time) <= MULTICLICK_TIMEOUT && within_travel(previous.position) => {
						previous.count.saturating_add(1)
					}
					_ => 1,
				};
				self.latest_press = Some(Press {
					button,
					time: now,
					position,
					count,
					dragged: false,
				});
				count
			}
			ElementState::Released => {
				let Some(press) = self.latest_press.as_mut().filter(|press| press.button == button) else {
					return 1;
				};
				press.dragged |= !within_travel(press.position);
				if press.dragged { 1 } else { press.count }
			}
		}
	}
}

#[derive(Default)]
struct ShakeTracker {
	samples: VecDeque<(PhysicalPosition<f64>, Duration)>,
	last: Option<Duration>,
}

// Keep heuristic and constants in sync with `detectShake` in `frontend/src/utility-functions/input.ts`.
impl ShakeTracker {
	const SENSITIVITY_DIRECTION_CHANGES: usize = 3;
	const SENSITIVITY_DISTANCE_TO_DISPLACEMENT_RATIO: f64 = 0.1;
	const DETECTION_WINDOW: Duration = Duration::from_millis(500);
	const DEBOUNCE: Duration = Duration::from_millis(1000);

	fn detect(&mut self, position: PhysicalPosition<f64>, now: Duration) -> bool {
		self.samples.push_back((position, now));

		while self.samples.front().is_some_and(|&(_, time)| now.saturating_sub(time) > Self::DETECTION_WINDOW) {
			self.samples.pop_front();
		}

		if self.samples.len() <= 3 || self.last.is_some_and(|time| now.saturating_sub(time) <= Self::DEBOUNCE) {
			return false;
		}

		let mut total_distance_squared = 0.;
		for i in 1..self.samples.len() {
			let (p1, _) = self.samples[i - 1];
			let (p2, _) = self.samples[i];
			total_distance_squared += (p2.x - p1.x).powi(2) + (p2.y - p1.y).powi(2);
		}

		let mut direction_changes = 0;
		let mut average = PhysicalPosition::new(0., 0.);
		let interior_count = self.samples.len() - 2;
		for i in 0..interior_count {
			let (p1, _) = self.samples[i];
			let (p2, _) = self.samples[i + 1];
			let (p3, _) = self.samples[i + 2];

			let vector1 = (p2.x - p1.x, p2.y - p1.y);
			let vector2 = (p3.x - p2.x, p3.y - p2.y);
			if vector1.0 * vector2.0 + vector1.1 * vector2.1 < 0. {
				direction_changes += 1;
			}

			average.x += p2.x;
			average.y += p2.y;
		}
		average.x /= interior_count as f64;
		average.y /= interior_count as f64;

		let (last, _) = self.samples[self.samples.len() - 1];
		let displacement_squared = (last.x - average.x).powi(2) + (last.y - average.y).powi(2);

		if Self::SENSITIVITY_DISTANCE_TO_DISPLACEMENT_RATIO * total_distance_squared >= displacement_squared && direction_changes >= Self::SENSITIVITY_DIRECTION_CHANGES {
			self.last = Some(now);
			self.samples.clear();
			return true;
		}

		false
	}
}
