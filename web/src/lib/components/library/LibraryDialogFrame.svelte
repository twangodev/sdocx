<script lang="ts">
	import { Dialog } from 'bits-ui';
	import type { Snippet } from 'svelte';

	let { busy, onClose, children }: {
		busy: boolean;
		onClose: () => void;
		children: Snippet;
	} = $props();

	function preventDismissWhileBusy(event: Event) {
		if (busy) event.preventDefault();
	}
</script>

<Dialog.Root
	open
	onOpenChange={(open) => {
		if (!open && !busy) onClose();
	}}
>
	<Dialog.Portal>
		<Dialog.Overlay class="fixed inset-0 z-70 bg-black/50" />
		<Dialog.Content
			class="fixed top-1/2 left-1/2 z-80 max-h-[90svh] w-[calc(100%-2rem)] max-w-md -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-md border border-subtle bg-bg p-5 shadow-2xl"
			onEscapeKeydown={preventDismissWhileBusy}
			onInteractOutside={preventDismissWhileBusy}
		>
			{@render children()}
		</Dialog.Content>
	</Dialog.Portal>
</Dialog.Root>
