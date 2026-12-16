<script lang="ts">
  // A live picture of one of the console's screens (RGB565 little-endian, base64).
  import type { ScreenFrame } from "../lib/types";

  interface Props {
    frame: ScreenFrame;
    width: number;
    height: number;
    label: string;
  }
  let { frame, width, height, label }: Props = $props();
  let canvas: HTMLCanvasElement | undefined = $state();

  $effect(() => {
    if (!canvas) return;
    const { width: w, height: h, data } = frame;
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d");
    if (!ctx || w <= 0 || h <= 0) return;
    const bytes = Uint8Array.from(atob(data), (ch) => ch.charCodeAt(0));
    const img = ctx.createImageData(w, h);
    const px = img.data;
    for (let i = 0, o = 0; i + 1 < bytes.length && o < px.length; i += 2, o += 4) {
      const v = bytes[i] | (bytes[i + 1] << 8);
      const r = (v >> 11) & 0x1f;
      const g = (v >> 5) & 0x3f;
      const b = v & 0x1f;
      px[o] = (r << 3) | (r >> 2);
      px[o + 1] = (g << 2) | (g >> 4);
      px[o + 2] = (b << 3) | (b >> 2);
      px[o + 3] = 255;
    }
    ctx.putImageData(img, 0, 0);
  });
</script>

<span class="wrap" role="img" aria-label={label}>
  <canvas bind:this={canvas} class="screen" style:width="{width}px" style:height="{height}px" data-live="true"
  ></canvas>
</span>

<style>
  .wrap {
    display: block;
    line-height: 0;
  }

  .screen {
    display: block;
    background: #000;
  }
</style>
