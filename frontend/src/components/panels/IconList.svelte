<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { iconListPanelLayout } from "/src/stores/portfolio";
</script>

<LayoutCol class="icon-set-panel icon-list-panel">
	<LayoutCol class="body" scrollableY={true}>
		<WidgetLayout layout={iconListPanelLayout} layoutTarget="IconListPanel" />
	</LayoutCol>
</LayoutCol>

<style lang="scss">
	// A fixed share of the panel (not the content's height), so the body scrolls instead of being cut off
	.icon-set-panel {
		height: 100%;
		flex: 1 1 100%;
		min-height: 0;

		.body {
			flex: 1 1 100%;
			min-height: 0;
			padding: 4px 8px 8px 8px;

			// Variant rows (recognized by their flush, narrow name button) are shorter, smaller and dimmer than their icon's row
			:global(.widget-span.row:has(> .text-button.flush.narrow)) {
				--row-height: 22px;
				min-height: 22px;
			}

			:global(.widget-span.row:has(> .text-button.flush.narrow) > *) {
				--widget-height: 18px;
			}

			:global(.text-button.flush.narrow) {
				font-size: 11px;
				font-family: "Source Code Pro", monospace;
			}

			:global(.text-button.flush.narrow:not(.emphasized)) {
				--button-text-color: var(--color-8-uppergray);
			}

			:global(.text-button.flush.narrow:not(.emphasized):hover) {
				--button-text-color: var(--color-e-nearwhite);
			}
		}
	}
</style>
