import { describe, expect, it } from "vitest";
import { navigation, router } from "./router";

describe("navigation", () => {
  it("lists the views in the order of spec §2, Statistics after Daily overview (R26)", () => {
    expect(navigation.map((n) => n.label)).toEqual([
      "Today",
      "Daily overview",
      "Statistics",
      "Clients & projects",
      "Archive",
      "Settings",
    ]);
  });

  it("links only to routes that exist, with matching titles", () => {
    for (const item of navigation) {
      const route = router.resolve(item.to);
      expect(route.matched).toHaveLength(1);
      expect(route.meta.title).toBe(item.label);
    }
  });
});
