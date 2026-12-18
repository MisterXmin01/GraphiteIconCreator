use super::utility_types::{GlobalVariable, IconSetConfig, VariableKind};
use crate::messages::prelude::*;

/// Which variants a regeneration rewrites.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum RegenerateScope {
	/// Every variant of every icon.
	All,
	/// Every variant of the checked icons (or the icon of the selection when none are checked).
	Families { bases: Vec<u64> },
	/// Just these variants.
	Variants { variants: Vec<u64> },
	/// Uses this variant as the source and rewrites its family's other variants from it.
	PropagateFrom { variant: u64 },
}

impl RegenerateScope {
	pub fn describe(&self) -> &'static str {
		match self {
			RegenerateScope::All => "the whole icon set",
			RegenerateScope::Families { .. } => "the selected icons and their variants",
			RegenerateScope::Variants { .. } => "the selected variants",
			RegenerateScope::PropagateFrom { .. } => "this variant's related copies",
		}
	}
}

/// The workflow tabs of the top toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ToolbarTab {
	#[default]
	Draw,
	Modify,
	GridAlign,
	VariantsExport,
}

/// A Box Editor field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BoxField {
	SizeX,
	SizeY,
	ScaleX,
	ScaleY,
	PositionX,
	PositionY,
	Rotation,
	CornerAll,
	CornerTopLeft,
	CornerTopRight,
	CornerBottomRight,
	CornerBottomLeft,
}

/// The rows of Box Editor fields that share a Uniform toggle and an increment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BoxRow {
	Size,
	Scale,
	Position,
	Rotation,
	Corners,
}

#[impl_message(Message, PortfolioMessage, IconSet)]
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum IconSetMessage {
	// Lifecycle
	Init,
	/// Runs once per frame to resend the panels whose inputs changed.
	Tick,
	/// The document or selection changed, so the panels and the code inspector need to be rebuilt.
	MarkDirty,

	// Project
	UpdateConfig {
		config: Box<IconSetConfig>,
		/// Short label for the undo step, when the change also rewrites the document.
		label: Option<String>,
	},
	ApplyPreset {
		size: f64,
	},

	// Icons
	NewIcon,
	/// Splits an icon sheet (an SVG of many icon groups laid out on a grid) into one icon artboard per group.
	ImportSheet {
		name: Option<String>,
		svg: String,
	},
	/// Multiplies the stroke weights inside these artboards, since scaling a layer doesn't scale its stroke.
	ScaleStrokes {
		artboards: Vec<u64>,
		factor: f64,
	},
	AdoptArtboards,
	SelectArtboard {
		artboard: u64,
		extend: bool,
	},
	RenameIcon {
		base: u64,
		id: String,
	},
	ToggleChecked {
		artboard: u64,
	},
	CheckAll {
		checked: bool,
	},
	DeleteChecked,
	Reflow,
	/// Lays out the icons without opening a new undo step, for use at the end of another batch action.
	ReflowWithinTransaction,

	// Variants
	GenerateMissing,
	RequestRegenerate {
		scope: RegenerateScope,
	},
	ConfirmRegenerate,
	CancelRegenerate,
	RecordHashes {
		variants: Vec<u64>,
	},

	// Top toolbar
	SetToolbarTab {
		tab: ToolbarTab,
	},

	// Box Editor
	SetBoxField {
		field: BoxField,
		value: f64,
	},
	SetBoxUniform {
		row: BoxRow,
		uniform: bool,
	},
	SetBoxIncrement {
		row: BoxRow,
		increment: f64,
	},
	StepBoxField {
		field: BoxField,
		direction: f64,
	},
	ApplyBox,
	ResetBox,
	ApplyCorners,

	// Layout tools
	Distribute {
		horizontal: bool,
	},
	MirrorSelected,
	RadialArraySelected,

	// Global variables
	AddVariable {
		kind: VariableKind,
	},
	UpdateVariable {
		index: usize,
		variable: GlobalVariable,
	},
	RemoveVariable {
		index: usize,
	},
	BindVariable {
		index: usize,
	},
	ApplyVariable {
		index: usize,
	},
	ApplyAllVariables,

	// Colors
	ApplyColor {
		color: String,
		stroke: bool,
	},
	AddPaletteColor,
	ReplaceColorAcrossSet {
		from: String,
		to: String,
	},

	// Global layers
	MakeSelectedLayersGlobal,

	// Code inspector, previews and export
	Rendered {
		request: u64,
		svg: Option<String>,
		raster: Option<(Vec<u8>, u32, u32)>,
	},
	CopyCode,
	Validate,
	Export,
}
