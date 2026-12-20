use super::utility_types::{GlobalVariable, GuideShape, IconSetConfig, VariableKind};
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
	/// The guide circles, rectangles and outlines drawn in every icon to snap to
	Guides,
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
	/// Moves the scale of these rectangle layers into their width and height, so their corners stay circular.
	BakeRectangleScales {
		layers: Vec<u64>,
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
	/// Shows or hides an icon's variants in the Icon List.
	ToggleExpanded {
		base: u64,
	},
	ExpandAll {
		expanded: bool,
	},
	/// Adds a folder holding the checked icons (or the selected ones).
	NewFolder,
	RenameFolder {
		index: usize,
		name: String,
	},
	/// Removes a folder; its icons stay, outside any folder.
	DeleteFolder {
		index: usize,
	},
	ToggleFolder {
		index: usize,
	},
	/// Moves the checked icons (or the selected ones) into a folder, or out of every folder for `None`.
	MoveToFolder {
		index: Option<usize>,
	},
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
	/// Shows a picture or SVG as a reference in its own locked, half see-through artboard, which is left out of every icon operation.
	/// Sets the fill of every selected shape (`None` removes it).
	SetSelectionFill { color: Option<graphene_std::Color> },
	/// Sets the stroke color of every selected shape (`None` removes the stroke paint).
	SetSelectionStroke { color: Option<graphene_std::Color> },
	/// Sets the stroke width of every selected shape.
	SetSelectionStrokeWidth { width: f64 },
	/// Joins the selected paths at their meeting ends into one continuous shape.
	JoinSelected,
	/// Picks which guide set the Variables panel edits: the shared one (`None`) or one icon size's own
	SetGuideEditSize { size: Option<f64> },
	/// Runs a command typed into the command line, such as `rect`, `pl` or `fillet 4`
	RunCommand { text: String },
	/// A named color (palette or color variable) was picked in a color picker: the selected shapes whose fill or stroke
	/// it changes become linked to it, and follow it when it's edited.
	SwatchPicked { swatch: crate::messages::layout::utility_types::widgets::input_widgets::ColorSwatch },
	/// Adds the outlines of an SVG file to the guide set being edited
	ImportGuideSvg { svg: String },
	/// Opens the guide set being edited in a new document, as paths to draw and change with every tool
	DrawGuides,
	/// Fills the guide drawing document just opened (the active one) with the guides, on an artboard of the icon size
	SetUpGuideDrawing { size: f64, svg: String },
	/// Turns everything drawn in the guide drawing document into the guide set it was opened for, and goes back to the icon set
	ApplyGuideDrawing,
	/// Leaves the guide drawing document without changing the guides
	CancelGuideDrawing,
	/// Replaces a guide set of the active document: one icon size's own (`Some`), or the shared one
	SetGuideShapes { size: Option<f64>, shapes: Vec<GuideShape> },
	ImportReference {
		name: Option<String>,
		svg: Option<String>,
		raster: Option<Vec<u8>>,
	},
	/// Adds a live path operation to the selected layers.
	AddPathOperation {
		operation: PathOperation,
	},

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

/// A live path operation the Modify tab adds to the selected layers. Each stays editable in the Properties panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PathOperation {
	OffsetPath,
	Simplify,
	Smooth,
	ClosePaths,
	ReversePaths,
}
