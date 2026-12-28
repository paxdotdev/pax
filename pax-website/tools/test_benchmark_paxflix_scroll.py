import asyncio
import unittest
from unittest.mock import AsyncMock, call, patch

import numpy as np
from copy import deepcopy

from scroll_benchmark_chrome import compositor_clock
from benchmark_paxflix_scroll import (
    black_scroll_edges, compound_report, crops, gesture_steps, label_steps, validate_cadence, validate_start,
    align_sustained, consensus, dispatch_sustained, measure_sustained, reference_poses, ruler_pattern,
    ruler_table, sustained_inputs, sustained_path, sustained_report, sustained_turns, sustained_visits,
    BEFORE_FIRST_WHEEL, mark_wheel_start, position_pointer, revealed_frames, sample_reveal,
    verified_reveal_geometry, verify_drained,
)


class DrainedStartTests(unittest.TestCase):
    def setUp(self):
        snapshot = dict(at=8200, appMounted=True, counts=[5602, 1, 0, 0, 0, 0])
        self.run_data = dict(gesture="sustained", geometry=dict(rails=[{}]*84), wheels=[dict(at=8400)],
                             mounts=dict(ready=snapshot, beforeWheel=dict(deepcopy(snapshot), at=8399)))

    def test_requires_full_route_and_stable_counts(self):
        for gesture in ("compound", "compound-coverage", "sustained", "sustained-full", "sustained-eager"):
            verify_drained(dict(self.run_data, gesture=gesture))
        with self.assertRaisesRegex(ValueError, "--gesture"):
            verify_drained(dict(self.run_data, gesture="sweep"))
        for count in (42, 83, 85):
            with self.assertRaisesRegex(ValueError, "84 shelves"):
                verify_drained(dict(self.run_data, geometry=dict(rails=[{}]*count)))
        verify_drained(dict(self.run_data, geometry=dict(rails=[{}]*42)), archived=True)
        for at, count in ((8401, 5602), (8199, 5602), (8399, 5603)):
            data = deepcopy(self.run_data)
            data["mounts"]["beforeWheel"].update(at=at, counts=[count, 1, 0, 0, 0, 0])
            with self.subTest(at=at, count=count), self.assertRaisesRegex(ValueError, "start window"):
                verify_drained(data)

    def test_split_route_requires_completed_stable_deferred_groups(self):
        for sample in self.run_data["mounts"].values():
            sample.update(counts=[0]*6, deferred=[85, 0])
        verify_drained(self.run_data)
        for name in ("ready", "beforeWheel"):
            for pair in (None, [0, 0], [85], [85, 1], [85, -1], [True, 0]):
                data = deepcopy(self.run_data)
                data["mounts"][name]["deferred"] = pair
                with self.subTest(name=name, pair=pair), self.assertRaisesRegex(ValueError, "empty mount"):
                    verify_drained(data)
        self.run_data["mounts"]["beforeWheel"]["deferred"] = [86, 0]
        with self.assertRaisesRegex(ValueError, "start window"):
            verify_drained(self.run_data)

    def test_wheel_and_film_share_live_offset_after_wall_clock_shift(self):
        # A 6 ms backward adjustment after navigation would place the
        # dispatch at 8394 ms, before the final page sample at 8399 ms.
        page = AsyncMock()
        page.evaluate.return_value = [18394, 8400]
        origin = asyncio.run(mark_wheel_start(page))
        with patch("time.time_ns", side_effect=[18394000000, 18414000000]):
            wheels = asyncio.run(dispatch_sustained(AsyncMock(), [(12, 0, "forward")], origin))
        verify_drained(dict(self.run_data, wheels=wheels))
        self.assertEqual(wheels[0]["at"], 8400)
        self.assertEqual(wheels[0]["completed"], 8420)
        self.assertAlmostEqual(18.402 * 1000 - origin - wheels[0]["at"], 8)

    def test_missing_evidence_and_pending_queues_are_not_drained(self):
        for name in ("ready", "beforeWheel"):
            data = deepcopy(self.run_data)
            data["mounts"][name]["appMounted"] = False
            with self.assertRaisesRegex(ValueError, "mounted app"):
                verify_drained(data)
            for counts in (None, [], [0]*6, [1, 0, 0, 1, 0, 0], [1, 0, 0, 0, 1, 0], [1, 0, 0, 0, 0, 1]):
                data = deepcopy(self.run_data)
                data["mounts"][name]["counts"] = counts
                with self.subTest(name=name, counts=counts), self.assertRaisesRegex(ValueError, "empty mount"):
                    verify_drained(data)


class RevealStartTests(unittest.TestCase):
    def setUp(self):
        self.reference = {"top":120, "bottom":760, "maxScroll":28836, "rulerX":0, "rulerTop":120,
                          "rails":[{"top":554.16 + 345*i, "height":255, "x":48, "width":292}
                                   for i in range(84)]}

        def measured(indices):
            return {**self.reference, "rails":[{**self.reference["rails"][i], "owner":str(100+i)}
                                               for i in indices]}

        self.reveal = {"loaderHiddenAt":2500, "measuredAt":2700, "verifiedAt":12500,
                       "setup":measured(range(7)), "live":measured([*range(7), 9]), "final":measured(range(84))}

    def test_only_compound_recordings_with_cached_references_can_start_at_reveal(self):
        for gesture in ("compound", "compound-coverage", "sustained", "sustained-full", "sustained-eager"):
            validate_start("reveal", gesture, "references")
            with self.assertRaisesRegex(ValueError, "--references"):
                validate_start("reveal", gesture, None)
        with self.assertRaisesRegex(ValueError, "--gesture"):
            validate_start("reveal", "sweep", "references")
        validate_start("shelves", "sweep", None)

    def test_reveal_without_pointer_samples_in_one_call_even_if_already_hidden(self):
        page = AsyncMock()
        page.evaluate.return_value = self.reveal
        reveal, target = asyncio.run(sample_reveal(page, "none", self.reference))
        self.assertIsNone(target)
        self.assertEqual(reveal, self.reveal)
        page.evaluate.assert_awaited_once_with(BEFORE_FIRST_WHEEL)
        page.mouse.move.assert_not_awaited()

    def test_reveal_pointer_moves_after_handoff_before_measuring_live_shelves(self):
        page = AsyncMock()
        page.evaluate.side_effect = [None, self.reveal]
        _, target = asyncio.run(sample_reveal(page, "card", self.reference))
        self.assertEqual(target, dict(mode="card", x=805, y=380))
        self.assertEqual(page.method_calls, [
            call.evaluate("() => window.scrollBenchmarkReveal.wait()"),
            call.mouse.move(805, 380),
            call.evaluate(BEFORE_FIRST_WHEEL),
        ])

    def test_missing_handoff_prevents_pointer_input(self):
        page = AsyncMock()
        page.evaluate.side_effect = TimeoutError
        with self.assertRaisesRegex(ValueError, "loader handoff"):
            asyncio.run(sample_reveal(page, "gutter", self.reference))
        page.mouse.move.assert_not_awaited()

    def test_prearmed_frames_use_capture_time_even_when_delivered_late(self):
        frames = [(12.508, "moving"), (12.499, "overlay"), (12.5, "initial")]
        self.assertEqual(revealed_frames(frames, 10000, self.reveal), [frames[0], frames[2]])
        self.assertEqual(self.reveal["beforeOverlayFrames"], 1)
        self.assertEqual(revealed_frames(frames[2:], 10000, self.reveal), frames[2:])
        self.assertEqual(self.reveal["beforeOverlayFrames"], 0)
        with self.assertRaisesRegex(ValueError, "No screencast frames"):
            revealed_frames(frames[1:2], 10000, self.reveal)

    def test_preserves_atlas_coordinates_and_uses_live_owners_even_with_gaps(self):
        self.reveal["final"]["rails"][0]["top"] += .00024
        layout = verified_reveal_geometry(self.reference, self.reveal, 2701)
        self.assertEqual(layout["rails"][0]["top"], 554.16)
        self.assertEqual([r["owner"] for r in layout["rails"]], [str(100+i) for i in range(84)])
        self.assertNotIn("owner", self.reference["rails"][0])

    def test_requires_a_live_partial_viewport_and_all_final_shelves(self):
        for phase, selection in [("setup", slice(1, None)), ("live", slice(None, 1)),
                                 ("live", slice(None)), ("final", slice(None, -1))]:
            with self.subTest(phase=phase, selection=selection), self.assertRaises(ValueError):
                result = deepcopy(self.reveal)
                result[phase]["rails"] = result["final"]["rails"][selection]
                verified_reveal_geometry(self.reference, result, 2701)
        self.reference["rails"].pop()
        with self.assertRaisesRegex(ValueError, "atlas"):
            verified_reveal_geometry(self.reference, self.reveal, 2701)

    def test_old_reference_layout_is_only_valid_for_rescoring(self):
        for layout in (self.reference, self.reveal["setup"], self.reveal["live"], self.reveal["final"]):
            layout["maxScroll"] = 14346
            layout["rails"] = layout["rails"][:42]
        with self.assertRaisesRegex(ValueError, "84 shelves"):
            verified_reveal_geometry(self.reference, self.reveal, 2701)
        verified_reveal_geometry(self.reference, self.reveal, 2701, archived=True)

    def test_rejects_moved_owners_even_when_the_same_ids_survive(self):
        for phase in ("setup", "live", "final"):
            with self.subTest(phase=phase), self.assertRaisesRegex(ValueError, "owner changed"):
                result = deepcopy(self.reveal)
                a, b = result[phase]["rails"][:2]
                a["owner"], b["owner"] = b["owner"], a["owner"]
                verified_reveal_geometry(self.reference, result, 2701)

    def test_rejects_missing_or_duplicated_identities_and_positions(self):
        for change in ({"owner":None}, {"owner":"100"}, self.reference["rails"][0]):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "duplicate"):
                result = deepcopy(self.reveal)
                result["final"]["rails"][1].update(change)
                verified_reveal_geometry(self.reference, result, 2701)

    def test_only_scrolled_vertical_coordinates_allow_rounding(self):
        for phase, key, delta in [("setup", "top", .0001), ("live", "width", 1), ("final", "top", .003),
                                  ("final", "x", .0001), ("final", "height", 1)]:
            with self.subTest(phase=phase, key=key), self.assertRaisesRegex(ValueError, "position"):
                result = deepcopy(self.reveal)
                result[phase]["rails"][-1][key] += delta
                verified_reveal_geometry(self.reference, result, 2701)
        for key in ("top", "bottom", "maxScroll", "rulerX", "rulerTop"):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "viewport"):
                result = deepcopy(self.reveal)
                result["final"][key] += 1
                verified_reveal_geometry(self.reference, result, 2701)

    def test_requires_hidden_loader_before_the_pre_wheel_sample_and_verification_after(self):
        for key, at in (("loaderHiddenAt", 2701), ("measuredAt", 2702), ("verifiedAt", 2700)):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "timing"):
                verified_reveal_geometry(self.reference, {**self.reveal, key:at}, 2701)


class CoverageGestureTests(unittest.TestCase):
    def setUp(self):
        # Full-window Paxflix at 1280 × 760, with the recorded 345 px shelf pitch.
        self.geo = {"top":120, "bottom":760, "maxScroll":28836,
                    "rails":[{"top":554.16 + 345*i, "height":255, "x":48, "width":292, "owner":str(i)}
                             for i in range(84)]}

    def test_sustained_sends_one_mouse_gesture_per_phase_and_preserves_visits(self):
        cdp = AsyncMock()
        steps = gesture_steps("sustained", self.geo)
        with patch("time.time_ns", side_effect=[i * 1000000 for i in range(32)]):
            wheels = asyncio.run(dispatch_sustained(cdp, steps, 0))
        self.assertEqual(len(wheels), 16)
        for call, row in zip(cdp.send.await_args_list, wheels, strict=True):
            method, args = call.args
            self.assertEqual(method, "Input.synthesizeScrollGesture")
            self.assertEqual(args["gestureSourceType"], "mouse")
            self.assertEqual((args["x"], args["y"]), (28, 380))
            self.assertTrue(args["preventFling"])
            self.assertEqual((args["yDistance"], args["speed"]), (-row["delta"], row["speed"]))
        self.assertEqual(wheels[3]["speed"], 16000)
        run = {"wheels":wheels, "geometry":self.geo}
        turns, phases = sustained_path(run)
        self.assertEqual([p for _, p in turns], [0, 13836, 2052, 13836, 2052, 13836])
        visits = sustained_visits(self.geo, turns, phases)
        self.assertEqual([sum(v["leg"] == i for v in visits) for i in range(5)], [41, 34, 34, 34, 34])
        wheels[3]["speed"] += 1
        with self.assertRaisesRegex(ValueError, "Unexpected sustained input"):
            sustained_path(run)

    def test_pointer_moves_once_and_keeps_all_phases_at_the_same_point(self):
        steps = gesture_steps("sustained-full", self.geo)
        for mode, x in (("none", 28), ("gutter", 28), ("card", 805)):
            page, cdp = AsyncMock(), AsyncMock()
            target = asyncio.run(position_pointer(page, mode, self.geo))
            wheels = asyncio.run(dispatch_sustained(cdp, steps, 0, target))
            if mode == "none":
                page.mouse.move.assert_not_awaited()
                self.assertIsNone(target)
            else:
                page.mouse.move.assert_awaited_once_with(x, 380)
                self.assertEqual(target, dict(mode=mode, x=x, y=380))
            self.assertEqual(len(wheels), 16)
            for call, plan in zip(cdp.send.await_args_list, sustained_inputs(steps), strict=True):
                args = call.args[1]
                self.assertEqual((args["x"], args["y"]), (x, 380))
                self.assertEqual((args["yDistance"], args["speed"]), (-plan["delta"], plan["speed"]))

    def test_pointer_respects_gutter_and_card_interior_at_other_sizes(self):
        page = AsyncMock()
        # At this width the proportional target falls in the 16 px card gap.
        with patch("benchmark_paxflix_scroll.VIEW", (1040, 640)):
            target = asyncio.run(position_pointer(page, "card", self.geo))
            self.assertTrue(356 + .15 * 292 <= target["x"] <= 356 + .85 * 292)
            self.assertEqual(target["y"], 320)
        with patch("benchmark_paxflix_scroll.VIEW", (480, 640)):
            target = asyncio.run(position_pointer(page, "gutter", {"rails":[dict(x=20, width=236)]}))
            self.assertTrue(0 < target["x"] < 20)

    def test_pointer_light_requires_sustained_input_and_neutral_references(self):
        for mode in ("gutter", "card"):
            for gesture in ("sustained", "sustained-full", "sustained-eager"):
                validate_start("drained", gesture, "references", pointer=mode)
                validate_start("reveal", gesture, "references", visual_only=True, pointer=mode)
                with self.assertRaisesRegex(ValueError, "--references"):
                    validate_start("shelves", gesture, None, pointer=mode)
            for gesture in ("sweep", "compound", "compound-coverage"):
                with self.assertRaisesRegex(ValueError, "--gesture"):
                    validate_start("shelves", gesture, "references", pointer=mode)
        validate_start("shelves", "sweep", None, pointer="none")

    def test_eager_starts_at_speed_and_distinguishes_repeated_entries(self):
        gesture = "sustained-eager"
        steps = gesture_steps(gesture, self.geo)
        wheels = [dict(w, at=i*2, completed=i*2+1) for i, w in enumerate(sustained_inputs(steps))]
        self.assertEqual([w["speed"] for w in wheels], [6000, 3000, 1000] * 7)
        run = dict(geometry=self.geo, wheels=wheels, gesture=gesture, visualOnly=True, cardEntrances="off")
        turns, phases = sustained_path(run)
        self.assertEqual([p for _, p in turns], [0, 10368, 3456, 10368])
        self.assertEqual(len(phases), len(wheels))
        film = []
        for i, (pose, _, phase) in enumerate([(0, 0, "initial"), *steps]):
            scores = {s:[s != 18 or not phase.startswith("down-")]*4 for s, _ in crops(self.geo, pose)}
            film.append(dict(frame=i, at=36*i, pose=pose, poses=[pose], shelves=scores, uncertain=[]))
        report = sustained_report(run, {"traceDisabled":True}, film)
        visits = [v for v in report["visits"] if v["shelf"] == 18]
        self.assertEqual([(v["leg"], v["first"], all(v["onEntry"])) for v in visits],
                         [(0, True, False), (1, False, True), (2, False, True)])
        self.assertFalse(visits[1]["priorCorrectReturn"])
        self.assertTrue(visits[2]["priorCorrectReturn"])
        with self.assertRaisesRegex(ValueError, "scroll range"):
            gesture_steps(gesture, dict(self.geo, maxScroll=10368))

    def test_full_catalog_extends_only_very_fast_motion_and_scores_the_last_shelf(self):
        steps = gesture_steps("sustained-full", self.geo)
        wheels = [dict(w, at=i*2, completed=i*2+1) for i, w in enumerate(sustained_inputs(steps))]
        for old, new in zip(sustained_inputs(gesture_steps("sustained", self.geo)), wheels, strict=True):
            self.assertEqual((old["phase"], old["speed"]), (new["phase"], new["speed"]))
            if old["speed"] != 16000:
                self.assertEqual(old["delta"], new["delta"])
        run = dict(geometry=self.geo, wheels=wheels, gesture="sustained-full", visualOnly=True, cardEntrances="off")
        turns, _ = sustained_path(run)
        self.assertEqual([p for _, p in turns], [0, 28812, 2052, 28812, 2052, 28812])
        self.assertEqual([s for group in reference_poses(self.geo).values() for s in group], list(range(1, 85)))

        # A blank final shelf on the first plunge must not be hidden by its later returns.
        film = []
        for i, (pose, _, phase) in enumerate([(0, 0, "initial"), *steps]):
            scores = {s:[s != 84 or phase != "very-fast"]*4 for s, _ in crops(self.geo, pose)}
            film.append(dict(frame=i, at=36*i, pose=pose, poses=[pose], uncertain=[], shelves=scores))
        report = sustained_report(run, {"traceDisabled":True}, film)
        self.assertEqual((report["gesture"], report["status"]), ("sustained-full", "visual-only"))
        self.assertEqual(report["coverage"]["first"], dict(total=84, scored=84, misses=1))
        self.assertGreater(report["coverage"]["maxEntryTravelPx"]["first"], 0)
        self.assertGreater(report["coverage"]["maxEntryTravelPx"]["revisit"], 0)
        self.assertEqual(report["coverage"]["revisit"], dict(total=308, scored=308, misses=0))
        self.assertTrue(all(turn["covered"] for turn in report["coverage"]["reversals"]))
        with self.assertRaisesRegex(ValueError, "Unexpected sustained input"):
            sustained_path(dict(run, gesture="sustained"))

    def test_full_catalog_rejects_clamped_or_short_approaches(self):
        with self.assertRaisesRegex(ValueError, "scroll range"):
            gesture_steps("sustained-full", dict(self.geo, maxScroll=28812))
        self.geo["rails"][-1]["top"] += 500
        with self.assertRaisesRegex(ValueError, "final shelf"):
            gesture_steps("sustained-full", self.geo)

    def test_only_nine_targets_move_and_all_visits_and_turns_stay_in_place(self):
        original = gesture_steps("compound", self.geo)
        adjusted = gesture_steps("compound-coverage", self.geo)
        self.assertEqual(len(original), 172)
        changed = {30, 76, 79, 91, 103, 134, 137, 149, 161}
        for i, ((pose, t, phase), step) in enumerate(zip(original, adjusted, strict=True), 1):
            self.assertEqual(step, (pose - (12 if i in changed else 0), t, phase))

        def visible(p):
            return {r["owner"] for r in self.geo["rails"] if r["top"]-p < 760 and r["top"]+255-p > 120}

        def scoreable(p):
            return {s for s, _ in crops(self.geo, p)}

        a = [0, *(p for p, _, _ in original)]
        b = [0, *(p for p, _, _ in adjusted)]
        for i in range(1, len(a)):
            self.assertEqual(visible(a[i]), visible(b[i]))
            self.assertEqual(scoreable(a[i]), scoreable(b[i]))
            self.assertGreater((a[i] - a[i-1]) * (b[i] - b[i-1]), 0)
            if i+1 < len(a) and (a[i] - a[i-1]) * (a[i+1] - a[i]) < 0:
                self.assertEqual(a[i-1:i+2], b[i-1:i+2])

    def test_clipped_bottom_band_is_open_at_zero_and_inclusive_at_twelve(self):
        for remaining, expected in [(0, 684), (.1, 672), (12, 672), (12.1, 684)]:
            with self.subTest(remaining=remaining):
                self.geo["rails"][0]["top"] = 684 + 120 - 255 + remaining
                self.assertEqual(gesture_steps("compound-coverage", self.geo)[29][0], expected)

    def test_rejects_adjustments_that_change_the_route(self):
        # Move a rail across the bottom visibility or scoring boundary at step 30.
        for top in (684 + 754, 684 + 710):
            with self.subTest(top=top), self.assertRaisesRegex(ValueError, "shelves at step 30"):
                self.geo["rails"][2]["top"] = top
                gesture_steps("compound-coverage", self.geo)
        # At step 2 a one-unit shift repeats step 1. Step 56 is a reversal.
        for step in (2, 56):
            pose = gesture_steps("compound", self.geo)[step-1][0]
            self.geo["rails"] = [{"top":pose + 120 - 20 + 6, "height":20}]
            with self.subTest(step=step), self.assertRaisesRegex(ValueError, f"wheel sequence at step {step}"):
                gesture_steps("compound-coverage", self.geo)


class CompoundVisitTests(unittest.TestCase):
    def setUp(self):
        # Shelf 1 leaves the viewport before the turn. Shelf 2 stays visible
        # through it. The two visits to position 100 have different meanings.
        self.poses = [0, 100, 200, 300, 400, 300, 200, 100, 0]
        phases = ["initial", "slow", "slow", "fast", "fast", *(["medium-reverse"] * 4)]
        steps = [{"pose":p, "phase":phase} for p, phase in zip(self.poses, phases)]
        geo = {"top":0, "bottom":200, "rails":[{"top":80, "height":100, "owner":"a"},
                                              {"top":350, "height":100, "owner":"b"}]}
        self.run = {"wheels":steps[1:], "geometry":geo, "initialSurfaces":[], "cardEntrances":"off"}
        self.capture = {"events":[], "overwritten":{}}
        self.areas = {0:{1:[]}, 100:{1:[]}, 200:{2:[]}, 300:{2:[]}, 400:{2:[]}}
        self.film = [{"at":36*i, "pose":p, "shelves":{s:[True]*4 for s in self.areas[p]}}
                     for i, p in enumerate(self.poses)]

    def report(self):
        return compound_report(self.run, self.capture, self.film, self.areas)

    def test_receipt_alone_does_not_prove_full_trace_coverage(self):
        tile = {"id":"layer-1", "generation":2}
        self.run["initialSurfaces"] = [{**tile, "key":"0:0", "hostSignature":"scroller:a"}]
        self.capture.update(startedAt=0, endedAt=288, admission=None, events=[
            {**tile, "contentRevision":3, "submission":1, "event":event, "at":at}
            for event, at in [("tile-submitted", 10), ("tile-published", 18)]])
        self.assertTrue(self.report()["coverage"]["traceComplete"])
        for change in ({"startedAt":1}, {"endedAt":287}, {"overwritten":{"events":1}},
                       {"admission":{"dropped":1}}):
            with self.subTest(change=change):
                result = compound_report(self.run, {**self.capture, **change}, self.film, self.areas)
                self.assertFalse(result["coverage"]["traceComplete"])
                self.assertEqual(result["status"], "incomplete")

    def test_return_requires_a_distinct_visit(self):
        self.film[7]["shelves"][1][1] = False
        report = self.report()
        returns = [v for v in report["visits"] if v["phase"] == "medium-reverse"]
        self.assertEqual([v["shelf"] for v in returns], [1])
        self.assertTrue(returns[0]["entryCovered"])
        self.assertEqual(returns[0]["seenBeforeExit"], [True]*4)
        self.assertEqual(returns[0]["onEntry"], [True, False, True, True])
        self.assertTrue(report["coverage"]["reversalCovered"])

    def test_missing_entry_keeps_later_mismatch(self):
        del self.film[7]
        self.film[-1]["shelves"][1][0] = False
        report = self.report()
        visit = next(v for v in report["visits"] if v["phase"] == "medium-reverse")
        self.assertIsNone(visit["onEntry"])
        self.assertEqual(report["phases"]["medium-reverse"]["firstMismatchFrame"], 7)
        self.assertEqual(report["status"], "incomplete")

    def test_coverage_variant_still_requires_the_entry_predecessor(self):
        self.run["gesture"] = "compound-coverage"
        del self.film[6]
        report = self.report()
        self.assertEqual(report["gesture"], "compound-coverage")
        visit = next(v for v in report["visits"] if v["entryStep"] == 7)
        self.assertFalse(visit["entryCovered"])
        self.assertIsNone(visit["onEntry"])

    def test_direction_is_unknown_after_skipped_turn(self):
        film = [{"pose":p} for p in (0, 100, 0)]
        label_steps(film, [{"pose":p, "phase":str(i)} for i, p in enumerate(self.poses)])
        self.assertNotIn("step", film[1])
        self.assertEqual((film[0]["step"], film[-1]["step"]), (0, 8))

    def test_pendulum_covers_each_turn_and_repeated_visit(self):
        geo = {"top":120, "bottom":760, "maxScroll":14346,
               "rails":[{"top":8000, "height":255, "owner":"a"}]}
        schedule = gesture_steps("compound", geo)
        wheels = [{"pose":p, "phase":phase} for p, _, phase in schedule]
        poses = [0, *(w["pose"] for w in wheels)]
        areas = {p:({1:[]} if 120 < 8000-p < 700 else {}) for p in poses}
        film = [{"at":36*i, "pose":p, "shelves":{s:[True]*4 for s in areas[p]}}
                for i, p in enumerate(poses)]
        report = compound_report({**self.run, "geometry":geo, "wheels":wheels}, self.capture, film, areas)
        turns = report["coverage"]["reversals"]
        self.assertEqual(len(turns), 4)
        self.assertTrue(all(t["covered"] and abs(t["incomingDelta"]) == 576
                            and t["outgoingDelta"] == -t["incomingDelta"] for t in turns))
        visits = report["visits"]
        self.assertEqual(len(visits), 5)
        self.assertNotIn("seenBeforeExit", visits[0])
        self.assertTrue(all(v["seenBeforeExit"] == [True]*4 for v in visits[1:]))


class CompositorClockTests(unittest.TestCase):
    def test_recorded_clock_is_required_only_for_requested_120_hz(self):
        validate_cadence({})
        validate_cadence({"requestedCadence":"native", "cadence":{"verified120Hz":False}})
        validate_cadence({"requestedCadence":"120", "cadence":{"verified120Hz":True}})
        for clock in (None, {}, {"verified120Hz":False}):
            with self.assertRaisesRegex(ValueError, "120 Hz unverified"):
                validate_cadence({"requestedCadence":"120", "cadence":clock})

    def begin(self, time, period=8333, pid=1, tid=2):
        return {"name": "Scheduler::BeginFrame", "pid": pid, "tid": tid, "ts": time,
                "args": {"args": {"interval_us": period, "frame_time_us": time}}}

    def events(self, *frames, end=50_000):
        return [
            {"name": "paxflix-wheel-start", "pid": 1, "ts": 0},
            {"name": "paxflix-wheel-end", "pid": 1, "ts": end},
            {"name": "thread_name", "pid": 1, "tid": 2, "args": {"name": "Compositor"}},
            *frames,
        ]

    def test_only_the_target_renderer_compositor_and_gesture_count(self):
        events = self.events(self.begin(8_333), self.begin(33_332), self.begin(50_001, 16666),
                             self.begin(10_000, 16666, pid=10), self.begin(10_000, 16666, tid=1))
        clock = compositor_clock(events)
        self.assertTrue(clock["verified120Hz"])
        self.assertEqual(clock["intervalUs"], {8333: 2})
        self.assertEqual(clock["maxObservationGapMs"], 25.0)

    def test_a_60hz_period_disqualifies_a_mixed_run(self):
        self.assertFalse(compositor_clock(self.events(self.begin(10000), self.begin(20000, 16666)))["verified120Hz"])

    def test_missing_clock_evidence_is_inconclusive(self):
        for events in [[], self.events(), self.events(self.begin(8333), self.begin(16666), end=200_000)]:
            with self.subTest(events=events):
                self.assertFalse(compositor_clock(events)["verified120Hz"])


class SustainedFilmTests(unittest.TestCase):
    def test_visual_control_requires_sustained_and_keeps_start_checks(self):
        for gesture in (None, "sweep", "compound", "compound-coverage"):
            with self.assertRaisesRegex(ValueError, "--visual-only"):
                validate_start("drained", gesture, None, visual_only=True)
        for gesture in ("sustained", "sustained-full", "sustained-eager"):
            validate_start("drained", gesture, None, visual_only=True)
        with self.assertRaisesRegex(ValueError, "--references"):
            validate_start("reveal", "sustained", None, visual_only=True)

    @patch("benchmark_paxflix_scroll.sustained_path")
    def test_visual_control_never_masks_a_lost_trace(self, path):
        run = dict(geometry=dict(top=0, bottom=120, rails=[dict(top=200, height=140, x=5, width=50)]),
                   cardEntrances="off", visualOnly=True)
        marker = {"traceDisabled":True}

        def score(capture, positions=(0, 150, 200, 400)):
            path.return_value = ([(0, 0), (400, 400)], {"down":dict(start=0, end=400, leg=0)})
            film = [dict(frame=i, at=i*8, poses=[p], pose=p, uncertain=[],
                         shelves={1:[False]*4} if 124 <= p <= 222 else {})
                    for i, p in enumerate(positions)]
            return sustained_report(run, capture, film)

        report = score(marker)
        self.assertEqual(report["status"], "visual-only")
        self.assertFalse(report["coverage"]["traceComplete"])
        self.assertEqual(report["coverage"]["first"]["misses"], 1)
        self.assertEqual(report["tileReceipts"], [])
        self.assertEqual(score(marker, [0, 150, 400])["status"], "incomplete")
        for capture in ({}, {"events":[]}, {**marker, "events":[]}):
            with self.assertRaisesRegex(ValueError, "visual-only"):
                score(capture)
        del run["visualOnly"]
        with self.assertRaisesRegex(ValueError, "visual-only"):
            score(marker)

    @patch("benchmark_paxflix_scroll.tile_receipts", return_value=[])
    @patch("benchmark_paxflix_scroll.trace_covers_film", return_value=True)
    @patch("benchmark_paxflix_scroll.sustained_path")
    def test_complete_route_requires_endpoints_and_observed_progress(self, path, trace, receipts):
        run = dict(geometry=dict(top=0, bottom=120, rails=[dict(top=200, height=140, x=5, width=50)]),
                   cardEntrances="off")

        def score(positions):
            path.return_value = ([(0, 0), (400, 400)], {"down":dict(start=0, end=400, leg=0)})
            film = [dict(frame=i, at=i*8, poses=[p], pose=p, uncertain=[],
                         shelves={1:[True]*4} if 124 <= p <= 222 else {})
                    for i, p in enumerate(positions)]
            return sustained_report(run, {}, film)["status"]

        self.assertEqual(score([0, 150, 200, 400]), "diagnostic")
        trace.return_value = False
        self.assertEqual(score([0, 150, 200, 400]), "incomplete")
        trace.return_value = True
        for positions in ([0, 150, 150, 400], [150, 200, 400], [0, 150, 200]):
            with self.subTest(positions=positions):
                self.assertEqual(score(positions), "incomplete")

    def scenario(self, positions, turn=400, bad=(), uncertain=()):
        # Scoreable at 124..222 but still intersects the viewport at 339.
        geo = {"top":0, "bottom":120, "rails":[{"top":200, "height":140, "x":5, "width":50}]}
        turns = [(0, 0), (turn, turn), (2 * turn, 0)]
        phases = {"down":dict(leg=0, end=turn), "up":dict(leg=1, end=2*turn)}
        film = []
        for i, p in enumerate(positions):
            poses = [] if p is None else p if isinstance(p, list) else [p]
            scored = poses and all(124 <= x <= 222 for x in poses) and i not in uncertain
            film.append(dict(frame=i, at=i*8, poses=poses, pose=poses[0] if poses else None,
                             shelves={1:[i not in bad]*4} if scored else {}))
        align_sustained(film, turns)
        visits = sustained_visits(geo, turns, phases)
        measure_sustained(geo, film, visits)
        return visits, sustained_turns(film, turns)[0]

    def test_black_edge_requires_both_missing_ruler_and_black_scroll_content(self):
        geo = dict(top=120, bottom=760, rulerX=0)
        im = np.zeros((380, 640, 3), np.float32)
        im[60:, :10] = 20  # darkest valid ruler stripe above black content
        self.assertEqual(black_scroll_edges(im, geo), [])
        im[60:75] = 0
        im[63:75, 110:140] = 90
        self.assertEqual(black_scroll_edges(im, geo), [])
        im[63:75, 110:140] = 0
        im[66, 125] = 19
        self.assertEqual(black_scroll_edges(im, geo), ["top"])
        im[-7:] = 0  # only five rows after excluding the clip boundary
        self.assertEqual(black_scroll_edges(im, geo), ["top"])
        im[-8:] = 0
        self.assertEqual(black_scroll_edges(im, geo), ["top", "bottom"])
        im[60:75, :10] = 91
        self.assertEqual(black_scroll_edges(im, geo), ["bottom"])

    def test_narrow_return_band_can_end_above_the_pose_reader(self):
        geo = dict(top=120, bottom=760, rulerX=0)
        im = np.full((380, 640, 3), 91, np.float32)
        # The position reader starts at film row 80. A full-width black
        # strip can hide the incoming artwork and leave that reader intact.
        im[60:68] = 0
        self.assertEqual(black_scroll_edges(im, geo), ["top"])
        im[67, :10] = 20
        self.assertEqual(black_scroll_edges(im, geo), [])

    @patch("benchmark_paxflix_scroll.sustained_path")
    def test_count_black_bands_without_assigning_unreadable_frames_to_shelves(self, path):
        run = dict(geometry=dict(top=0, bottom=120, rails=[dict(top=200, height=140, x=5, width=50)]),
                   cardEntrances="off", visualOnly=True)
        path.return_value = ([(0, 0), (400, 400)], {"down":dict(start=0, end=400, leg=0)})
        film = [dict(frame=i, at=i*8, poses=[] if p is None else [p], pose=p, uncertain=[],
                     shelves={1:[True]*4} if p in (150, 200) else {})
                for i, p in enumerate([0, None, 150, 200, 400])]
        film[1]["blackScrollEdges"] = ["top", "bottom"]
        film[3]["blackScrollEdges"] = ["bottom"]
        report = sustained_report(run, {"traceDisabled":True}, film)
        self.assertEqual(report["status"], "incomplete")
        self.assertEqual(report["coverage"]["blackScrollEdgeFrames"], 2)
        self.assertEqual(report["coverage"]["unreadableBlackScrollEdgeFrames"], 1)
        self.assertEqual(report["coverage"]["badShelfSamples"], 0)
        self.assertIsNone(report["visits"][0]["onEntry"])

    def test_integer_table_preserves_even_and_odd_lanczos_phase(self):
        geo = dict(maxScroll=28836, rulerTop=120)
        band = slice(80, 360)
        table = ruler_table(geo, band)
        for p in (0, 1, 77, 185, 186, 187, 1101, 1500, 28811, 28812, 28836):
            np.testing.assert_array_equal(table[p], ruler_pattern(geo, p)[band])

    def test_all_offsets_must_agree_on_all_four_crops(self):
        yes, no = [True]*4, [False]*4
        scores, uncertain = consensus([{1:yes, 2:no, 3:yes, 4:no, 5:yes},
                                       {1:yes, 2:no, 3:no, 5:[True]*3+[None]}])
        self.assertEqual(scores, {1:yes, 2:no})
        self.assertEqual(uncertain, [3, 4, 5])

    def test_exact_extremum_and_verified_return(self):
        (first, back), turn = self.scenario([0, 100, 124, 222, 340, 400, 290, 222, 150, 0], bad={7})
        self.assertTrue(turn["covered"])
        self.assertTrue(first["first"])
        self.assertEqual((first["entryPose"], back["entryPose"]), (124, 222))
        self.assertEqual(back["onEntry"], [False]*4)
        self.assertEqual((back["badSamples"], back["firstComplete"], back["gapMs"]), (1, 8, 8))
        self.assertEqual((back["priorCorrectFrame"], back["exitFrame"]), (3, 5))
        self.assertTrue(back["priorCorrectReturn"])

    def test_entry_travel_is_distance_from_first_scoreable_crop_in_both_directions(self):
        (first, back), _ = self.scenario([0, [150, 152], 400, 200, 0])
        self.assertEqual(first["entryTravelPx"], [26, 28])
        self.assertEqual(back["entryTravelPx"], [22, 22])
        # One crop might be just before the apex or just after it.
        (visit,), _ = self.scenario([0, 150, 0], turn=200)
        self.assertEqual(visit["entryTravelPx"], [26, 126])

    def test_planned_visits_survive_missing_samples(self):
        visits, _ = self.scenario([0, 400, 0])
        self.assertEqual([v["reason"] for v in visits], ["no sample"] * 2)
        self.assertEqual([v["entryTravelPx"] for v in visits], [None, None])
        self.assertFalse(visits[1]["first"])

    def test_no_later_substitute_for_uncertain_or_unreadable_entry(self):
        for positions, unsure in (([0, [123, 124], 180, 400, 0], ()),
                                  ([0, 124, 180, 400, 0], (1,)),
                                  ([0, None, 180, 400, 0], ())):
            (first, _), _ = self.scenario(positions, uncertain=unsure)
            self.assertIsNone(first["onEntry"])
            self.assertIsNone(first["entryTravelPx"])
            self.assertEqual(first["firstComplete"], 2)

    def test_return_requires_prior_correctness_and_filmed_full_exit(self):
        (_, back), _ = self.scenario([0, 150, 400, 210, 0], bad={1})
        self.assertFalse(back["priorCorrectReturn"])
        for turn, observed in ((320, 320), (340, [339, 340])):
            (_, back), _ = self.scenario([0, 150, observed, 210, 0], turn=turn)
            self.assertIsNone(back["exitFrame"])
            self.assertFalse(back["priorCorrectReturn"])

    def test_missing_turn_and_illegal_path(self):
        _, turn = self.scenario([0, 140, 370, 360, 170, 0])
        self.assertFalse(turn["covered"])
        self.assertEqual(turn["nearest"], 370)
        with self.assertRaisesRegex(ValueError, "No ordered ruler alignment"):
            self.scenario([0, 150, 400, 0, 400, 0])


if __name__ == "__main__":
    unittest.main()
