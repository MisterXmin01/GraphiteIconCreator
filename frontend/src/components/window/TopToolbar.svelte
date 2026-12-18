<script lang="ts">
	import LayoutRow from "/src/components/layout/LayoutRow.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { topToolbarLayout } from "/src/stores/portfolio";
</script>

<!-- The tabbed workflow toolbar (Draw, Modify, Grid & Align, Variants & Export) along the top of the window -->
<LayoutRow class="top-toolbar" scrollableX={true}>
	<WidgetLayout layout={topToolbarLayout} layoutTarget="TopToolbar" />
</LayoutRow>

<style lang="scss">
	.top-toolbar {
		flex: 0 0 auto;
		height: 36px;
		padding: 0 8px;
		align-items: center;
		background: var(--color-2-mildblack);
		border-bottom: 1px solid var(--color-1-nearblack);

		:global(.widget-span) {
			flex-wrap: nowrap;
		}
	}
</style>
