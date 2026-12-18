#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash)]
pub enum SelectionMode {
	#[default]
	Touched = 0,
	Enclosed = 1,
	Directional = 2,
}

impl std::fmt::Display for SelectionMode {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			SelectionMode::Touched => write!(f, "Touched"),
			SelectionMode::Enclosed => write!(f, "Enclosed"),
			SelectionMode::Directional => write!(f, "Directional"),
		}
	}
}

impl SelectionMode {
	pub fn tooltip_description(&self) -> &'static str {
		match self {
			SelectionMode::Touched => "Select all layers at least partially covered by the dragged selection area.",
			SelectionMode::Enclosed => "Select only layers fully enclosed by the dragged selection area.",
			SelectionMode::Directional => r#""Touched" for leftward drags, "Enclosed" for rightward drags."#,
		}
	}
}

/// How the interface is sized and which touch aids it shows.
#[cfg_attr(feature = "wasm", derive(tsify::Tsify))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Hash)]
pub enum InputMode {
	/// Follows the device: Spacious on a touchscreen, Compact otherwise.
	#[default]
	Auto,
	/// Dense layout for keyboard, mouse and touchpad.
	Compact,
	/// Spacious layout with 44–48 px targets, a floating quick bar, long-press menus and on-screen modifier keys.
	Touch,
	/// Compact layout with the touch aids available.
	Hybrid,
}

impl InputMode {
	pub const ALL: [InputMode; 4] = [InputMode::Auto, InputMode::Compact, InputMode::Touch, InputMode::Hybrid];

	pub fn label(self) -> &'static str {
		match self {
			InputMode::Auto => "Auto",
			InputMode::Compact => "Keyboard & Touchpad (Compact)",
			InputMode::Touch => "Touchscreen (Spacious)",
			InputMode::Hybrid => "Hybrid",
		}
	}
}
