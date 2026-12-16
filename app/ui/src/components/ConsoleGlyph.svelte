<script lang="ts">
  // The rail's Console icon: the console seen from the front (faders and the main screen).
  let { size = 20 }: { size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <rect x="2" y="5" width="20" height="14" rx="2" />
  <path d="M7 9v6M10.5 9v6" />
  <rect x="14" y="9" width="4" height="3" rx="0.5" />
</svg>
