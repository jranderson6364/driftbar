import { describe, expect, it } from "vitest";
import { glassAttr } from "./index";

describe("glassAttr", () => {
  it("uses the CSS tint only when there is no native glass", () => {
    expect(glassAttr("none")).toBe("css");
    expect(glassAttr("backdrop")).toBe("native");
    expect(glassAttr("acrylic")).toBe("native");
    expect(glassAttr("blur")).toBe("native");
  });
});
