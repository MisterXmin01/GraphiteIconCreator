<script lang="ts">
	import LayoutCol from "/src/components/layout/LayoutCol.svelte";
	import WidgetLayout from "/src/components/widgets/WidgetLayout.svelte";
	import { boxEditorPanelLayout } from "/src/stores/portfolio";
</script>

<LayoutCol class="icon-set-panel box-editor-panel">
	<LayoutCol class="body" scrollableY={true}>
		<WidgetLayout layout={boxEditorPanelLayout} layoutTarget="BoxEditorPanel" />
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
