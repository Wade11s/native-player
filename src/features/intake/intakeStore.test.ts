import { expect, test } from "nsh/test";

import { normalizeIntakePlan, normalizeScanSummary } from "./intakeStore";

test("normalizeScanSummary maps Rust snake_case JSON fields", () => {
  const summary = normalizeScanSummary({
    root: "/tmp/videos",
    is_recursive: true,
    files: [{ path: "/tmp/videos/a.mp4", name: "a.mp4", title: "a", kind: "video" }],
    count: 1,
    is_truncated: true,
    notice: "truncated at limit",
  });
  expect(summary.isRecursive).toBe(true);
  expect(summary.isTruncated).toBe(true);
  expect(summary.count).toBe(1);
  expect(summary.notice).toBe("truncated at limit");
});

test("normalizeIntakePlan maps Rust snake_case placement fields", () => {
  const plan = normalizeIntakePlan({
    placements: [
      {
        cell_id: "cell-1",
        replaces_target: true,
        uri: "/tmp/videos/a.mp4",
        title: "a.mp4",
        kind: "video",
        is_list: true,
        list_index: 2,
        group_index: 1,
      },
    ],
    intent: "apply",
    options: ["insert"],
    skipped: [],
    notices: [],
    is_empty: false,
  });
  expect(plan.isEmpty).toBe(false);
  expect(plan.placements[0]).toEqual({
    cellId: "cell-1",
    replacesTarget: true,
    uri: "/tmp/videos/a.mp4",
    title: "a.mp4",
    kind: "video",
    isList: true,
    listIndex: 2,
    groupIndex: 1,
  });
});
