<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { colorsPanelLayout } from "/src/stores/portfolio";
</script>

<LayoutCol class="icon-set-panel colors-panel">
	<LayoutCol class="body" scrollableY={true}>
		<WidgetLayout layout={colorsPanelLayout} layoutTarget="ColorsPanel" />
	</LayoutCol>
</LayoutCol>

<style lang="scss">
	.icon-set-panel {
		flex-grow: 1;

		.body {
			padding: 4px 8px 8px 8px;
		}
	}
</style>
