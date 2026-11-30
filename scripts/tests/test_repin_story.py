import importlib.util
from pathlib import Path
import tempfile
import unittest


HELPER = Path(__file__).resolve().parents[1] / "repin.py"
spec = importlib.util.spec_from_file_location("repin", HELPER)
repin = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repin)


class StoryResolutionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        tracker = self.root / repin.TRACKER
        tracker.parent.mkdir(parents=True)
        tracker.write_text(
            "development_status:\n"
            "  epic-20: in-progress\n"
            "  20-13-historical: in-progress\n"
            "  20-14-finished: done\n"
            "  23-1-old-tracker-key: review\n",
            encoding="utf-8",
        )
        index = self.root / "_bmad-output/initiative-test/tickets"
        index.mkdir(parents=True)
        (index / "tickets.toml").write_text(
            '[[epic]]\nid = 23\nslug = "epic-test"\n', encoding="utf-8"
        )
        self.tickets = index / "epic-test/tickets"
        self.tickets.mkdir(parents=True)
        (self.tickets / "tickets.toml").write_text(
            '[[entry]]\nid = 9\ntype = "story"\ntitle = "Native ticket"\n'
            '[[entry]]\nid = 1\ntype = "story"\nv6_key = "23-1-mcp-oauth-client"\n'
            '[[entry]]\nid = "0b"\ntype = "bug"\nv6_key = "23-0b-connection"\n'
            '[[entry]]\nid = 2\ntype = "story"\nv6_key = "23-2-finished"\n'
            '[[entry]]\nid = 3\ntype = "story"\nv6_key = "23-3-dropped"\n',
            encoding="utf-8",
        )
        self.plan("oauth", "1", "in-progress")
        self.plan("finished", "2", "done")
        self.plan("dropped", "3", "dropped")

    def plan(self, name, ticket, status):
        (self.tickets / f"story-{name}-plan.md").write_text(
            f"---\nticket: '{ticket}'\nstatus: {status}\n---\n", encoding="utf-8"
        )

    def test_reference_and_v6_key_resolve_to_historical_key(self):
        for story in ("23.1", "23-1-mcp", "23-1-mcp-oauth-client"):
            with self.subTest(story=story):
                self.assertEqual(repin.resolve_story(self.root, story), "23-1-mcp-oauth-client")
        self.assertEqual(repin.resolve_story(self.root, "23.0b"), "23-0b-connection")

    def test_done_and_dropped_v7_are_refused(self):
        for story, status in (("23.2", "done"), ("23.3", "dropped")):
            with self.subTest(status=status), self.assertRaisesRegex(repin.Refuse, status):
                repin.resolve_story(self.root, story)

    def test_historical_tracker_behaviour(self):
        self.assertEqual(repin.resolve_story(self.root, "20-13"), "20-13-historical")
        with self.assertRaisesRegex(repin.Refuse, "done"):
            repin.resolve_story(self.root, "20-14")
        with self.assertRaisesRegex(repin.Refuse, "epic row"):
            repin.resolve_story(self.root, "epic-20")

    def test_native_v7_ticket_does_not_break_other_resolutions(self):
        self.assertEqual(repin.resolve_story(self.root, "23.9"), "23.9")
        self.assertEqual(repin.resolve_story(self.root, "23.1"), "23-1-mcp-oauth-client")
        self.assertEqual(repin.resolve_story(self.root, "20-13"), "20-13-historical")

    def test_ambiguous_prefix_across_sources_is_refused(self):
        with self.assertRaisesRegex(repin.Refuse, "ambiguous prefix"):
            repin.resolve_story(self.root, "23-1")

    def test_migrated_key_uses_v7_status_not_stale_tracker_status(self):
        tracker = self.root / repin.TRACKER
        with tracker.open("a", encoding="utf-8") as f:
            f.write("  23-2-finished: in-progress\n")
        with self.assertRaisesRegex(repin.Refuse, "done"):
            repin.resolve_story(self.root, "23-2")

    def test_duplicate_plans_refused(self):
        self.plan("duplicate", "1", "done")
        with self.assertRaisesRegex(repin.Refuse, "duplicate plan"):
            repin.resolve_story(self.root, "23.1")


if __name__ == "__main__":
    unittest.main()
