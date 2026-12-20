<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { topToolbarLayout } from "/src/stores/portfolio";
</script>

<!-- The tabbed workflow toolbar: a strip of tabs (Draw, Modify, Grid & Align, Variants & Export) above the open tab's tools -->
<LayoutCol class="top-toolbar">
	<!-- Every tab's tools are stacked in one place and only the open tab's (sent first) is shown, so the toolbar keeps the height of its tallest tab -->
	<div class="top-toolbar-rows">
		<WidgetLayout layout={topToolbarLayout} layoutTarget="TopToolbar" />
	</div>
</LayoutCol>

<style lang="scss">
	.top-toolbar {
		flex: 0 0 auto;
		margin: 0 4px 4px;
		border-radius: 6px;
		overflow: hidden;
		background: var(--color-1-nearblack);

		// The tab strip, shaped like the panels' tab bars
		:global(.widget-span.row:first-child) {
			--row-height: 28px;
			min-height: 28px;
			flex-wrap: nowrap;
			overflow-x: auto;
			scrollbar-width: none;
			// Room after the last tab for the open tab's rounded fillet
			padding-right: 16px;
		}

		// Each tab fills the strip's full height, which the larger widgets after the tabs (like the command line in Touchscreen mode)
		// can make taller than a tab, so the open tab always reaches down to the tool row without a gap
		:global(.widget-span.row:first-child > .text-button) {
			--widget-height: 28px;
			align-self: stretch;
			height: auto;
			min-height: 28px;
			margin: 0;
			padding: 0 12px;
			position: relative;
			flex: 0 0 auto;
			border-radius: 6px 6px 0 0;
			--button-background-color: none;
			--button-text-color: var(--color-b-lightgray);
		}

		:global(.widget-span.row:first-child > .text-button:hover) {
			--button-background-color: none;
			--button-text-color: var(--color-f-white);
		}

		// The open tab joins the tool row below it, with the same rounded fillets as an open document tab
		:global(.widget-span.row:first-child > .text-button.emphasized) {
			--button-background-color: var(--color-3-darkgray);
			--button-text-color: var(--color-f-white);
		}

		:global(.widget-span.row:first-child > .text-button.emphasized:not(:first-child)::before),
		:global(.widget-span.row:first-child > .text-button.emphasized::after) {
			content: "";
			width: 16px;
			height: 8px;
			position: absolute;
			bottom: 0;
		}

		:global(.widget-span.row:first-child > .text-button.emphasized:not(:first-child)::before) {
			left: -16px;
			border-bottom-right-radius: 8px;
			box-shadow: 8px 0 0 0 var(--color-3-darkgray);
		}

		:global(.widget-span.row:first-child > .text-button.emphasized::after) {
			right: -16px;
			border-bottom-left-radius: 8px;
			box-shadow: -8px 0 0 0 var(--color-3-darkgray);
		}

		// A divider between two tabs that aren't open, like the document tabs
		:global(.widget-span.row:first-child > .text-button:not(.emphasized) + .text-button:not(.emphasized)::before) {
			content: "";
			position: absolute;
			left: 0;
			top: 6px;
			width: 1px;
			height: 16px;
			background: var(--color-5-dullgray);
		}

		.top-toolbar-rows {
			display: grid;
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: auto auto;
		}

		:global(.widget-span.row:nth-child(n + 2)) {
			grid-row: 2;
			grid-column: 1;
		}

		// The other tabs' tools only take up room, so switching tabs never changes the toolbar's height
		:global(.widget-span.row:nth-child(n + 3)) {
			visibility: hidden;
			pointer-events: none;
		}

		// The open tab's tools, which wrap onto more rows when the window is too narrow for one
		:global(.widget-span.row:nth-child(n + 2)) {
			flex-wrap: wrap;
			align-items: center;
			padding: 2px 8px;
			background: var(--color-3-darkgray);
			border-radius: 0 6px 6px 6px;
		}

		:global(.widget-span.row:nth-child(n + 2) > *) {
			flex-shrink: 0;
		}
	}
</style>
