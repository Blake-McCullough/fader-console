import "@testing-library/jest-dom/vitest";

// jsdom draws nothing: canvases have no 2D context there
HTMLCanvasElement.prototype.getContext = (() => null) as unknown as HTMLCanvasElement["getContext"];
