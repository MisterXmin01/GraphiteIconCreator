<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { variablesPanelLayout } from "/src/stores/portfolio";
</script>

<LayoutCol class="icon-set-panel variables-panel">
	<LayoutCol class="body" scrollableY={true}>
		<WidgetLayout layout={variablesPanelLayout} layoutTarget="VariablesPanel" />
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
		}
	}
</style>
