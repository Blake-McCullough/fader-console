<script lang="ts">
  import type { ChipState } from "../lib/model";

  let { chip, compact = false }: { chip: ChipState; compact?: boolean } = $props();
</script>

<span class="conn {chip.tone}" class:compact title={chip.title || undefined} role="status">
  <span class="dot" aria-hidden="true"></span>
  {chip.text}
</span>

<style>
  .conn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 35px;
    padding: 0 14px;
    box-sizing: border-box;
    border-radius: 18px;
    background: var(--raised);
    color: var(--muted);
    font-size: 13.5px;
    font-weight: 500;
    white-space: nowrap;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--off-dot);
    flex: none;
  }

  .ok {
    background: var(--ok-chip);
    color: var(--ok-text);
  }

  .ok .dot {
    background: var(--ok-dot);
  }

  .warn {
    background: #2a2414;
    color: #f2cf87;
  }

  .warn .dot {
    background: var(--warn-dot);
  }

  .home {
    background: var(--master-chip);
    color: var(--master-chip-text);
  }

  .home .dot {
    background: var(--accent);
  }
</style>
