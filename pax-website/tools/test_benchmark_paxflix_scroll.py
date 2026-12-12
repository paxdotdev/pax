import unittest

from scroll_benchmark_chrome import compositor_clock
from benchmark_paxflix_scroll import compound_report, gesture_steps, label_steps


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


if __name__ == "__main__":
    unittest.main()
