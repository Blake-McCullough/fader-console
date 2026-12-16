<script lang="ts">
  // Shows the current question from lib/dialogs: Enter answers it, Esc cancels.
  import { tick } from "svelte";
  import { dialogs } from "../lib/dialogs.svelte";

  let box: HTMLDivElement | undefined = $state();
  let value = $state("");
  let returnTo: HTMLElement | null = null;
  const d = $derived(dialogs.current);

  $effect(() => {
    if (!d) return;
    returnTo = document.activeElement as HTMLElement | null;
    if (d.kind === "ask") value = d.value;
    tick().then(() => {
      const input = box?.querySelector<HTMLInputElement>("input");
      if (input) {
        input.focus();
        input.select();
      } else box?.querySelector<HTMLButtonElement>("button.primary")?.focus();
    });
  });

  function close(answer: boolean) {
    const cur = dialogs.current;
    if (!cur) return;
    dialogs.current = null;
    if (cur.kind === "ask") cur.resolve(answer ? value : null);
    else if (cur.kind === "confirm") cur.resolve(answer);
    else cur.resolve();
    returnTo?.focus?.();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      close(false);
    } else if (e.key === "Tab" && box) {
      // keep Tab inside the dialog
      const f = [...box.querySelectorAll<HTMLElement>("input, button")];
      const i = f.indexOf(document.activeElement as HTMLElement);
      const next = e.shiftKey ? (i <= 0 ? f.length - 1 : i - 1) : (i + 1) % f.length;
      f[next]?.focus();
      e.preventDefault();
    }
  }
</script>

{#if d}
  <div class="overlay" role="presentation">
    <div
      bind:this={box}
      class="dialog"
      role={d.kind === "ask" ? "dialog" : "alertdialog"}
      aria-modal="true"
      aria-labelledby="dialog-title"
      aria-describedby="dialog-text"
      tabindex="-1"
      onkeydown={keydown}
    >
      <h2 id="dialog-title">{d.title}</h2>
      <form
        onsubmit={(e) => {
          e.preventDefault();
          close(true);
        }}
      >
        {#if d.kind === "ask"}
          <label id="dialog-text" for="dialog-input">{d.text}</label>
          <input id="dialog-input" class="field" type="text" bind:value autocomplete="off" spellcheck="false" />
        {:else}
          <p id="dialog-text">{d.text}</p>
        {/if}
        <div class="buttons">
          {#if d.kind === "ask"}
            <button type="button" class="raised" onclick={() => close(false)}>Cancel</button>
            <button type="submit" class="raised primary">OK</button>
          {:else if d.kind === "confirm"}
            <button type="button" class="raised" onclick={() => close(false)}>No</button>
            <button type="submit" class="raised primary">Yes</button>
          {:else}
            <button type="submit" class="raised primary">OK</button>
          {/if}
        </div>
      </form>
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(4, 6, 9, 0.6);
  }

  .dialog {
    width: min(440px, calc(100vw - 40px));
    padding: 20px;
    box-sizing: border-box;
    background: var(--card);
    border: 1px solid var(--raised-border);
    border-radius: 18px;
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.55);
    outline: none;
  }

  h2 {
    margin: 0 0 10px;
    font-family: var(--display);
    font-size: 18px;
    font-weight: 600;
  }

  p,
  label {
    display: block;
    margin: 0 0 12px;
    color: var(--text);
    font-size: 14px;
  }

  input {
    width: 100%;
    margin-bottom: 16px;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
