"""What `run.json` says of where a run came from, and what `--resume` holds a later instance against."""
from __future__ import annotations

import json

from kbench import lifecycle, provenance, report, runner

from .runs import RunCase

URL = "http://127.0.0.1:11434/v1"


class ProvenanceTest(RunCase):
    def setUp(self):
        super().setUp()
        self.digest_of_model, self.asked = "4fd270ee", []
        self.found["settings"]["KASTELLAN_LLM_LOCAL_URL"] = URL
        self.write_instance()

        def get(address):
            self.asked.append(address)
            if self.digest_of_model is None:
                raise OSError("no such server")
            return {"models": [{"name": "m", "digest": self.digest_of_model}]}

        self.patch(provenance, "http_get", get)

    def run_json(self):
        return json.loads((self.dir / "run.json").read_text())

    def test_run_json_holds_the_generator_the_tool_and_the_model(self):
        self.go()
        run = self.run_json()
        self.assertEqual((run["generator_version"], run["tool_sha256"], run["model_digest"]),
                         (6, provenance.tool_sha256(), "4fd270ee"))
        self.assertEqual(self.asked, ["http://127.0.0.1:11434/api/tags"])

    def test_a_server_that_gives_no_digest_does_not_stop_the_run(self):
        self.digest_of_model = None
        self.assertEqual(self.go(), 0)
        self.assertIsNone(self.run_json()["model_digest"])
        self.assertIn(report.NO_MODEL_DIGEST, report.report(self.dir)[0]["notices"])

    def test_resume_refuses_a_tag_that_now_points_at_another_model(self):
        self.go()
        self.children.clear()
        self.digest_of_model = "0000aaaa"
        with self.assertRaisesRegex(lifecycle.Refused, "model_digest was 4fd270ee, now it is 0000aaaa"):
            self.go(resume=True)
        self.assertEqual(self.children, [])

    def test_resume_goes_on_with_another_version_of_the_tool_and_with_a_run_from_before_the_digest(self):
        """A fault in kbench found in the middle of a run can be mended and the run gone on with."""
        self.go()
        run = self.run_json()
        run["tool_sha256"] = "other"
        del run["model_digest"]
        (self.dir / "run.json").write_text(json.dumps(run))
        self.assertEqual(self.go(resume=True), 0)

    def test_the_report_says_where_the_run_came_from(self):
        self.go()
        made, _ = report.report(self.dir)
        run = self.run_json()
        self.assertEqual(made["provenance"], {
            "commit": "abc", "dirty": True, "generator_version": 6, "tool_sha256": provenance.tool_sha256(),
            "model": "m", "model_digest": "4fd270ee",
            "binaries_sha256": provenance.tree_sha256({"kastellan": "d1"}),
            "prompts_sha256": provenance.tree_sha256(run["prompts_sha256"]),
            "questions_sha256": self.digest, "memory_sha256": self.memory_digest})
        text = report.markdown(made)
        self.assertIn("## Provenance", text)
        for value in made["provenance"].values():
            if isinstance(value, str):
                self.assertIn(value, text)
        self.assertNotIn(report.NO_MODEL_DIGEST, made["notices"])

    def test_the_report_of_a_run_from_before_these_were_kept_leaves_them_open(self):
        self.go()
        run = self.run_json()
        for name in ("generator_version", "tool_sha256", "model_digest", "binaries_sha256", "prompts_sha256"):
            del run[name]
        (self.dir / "run.json").write_text(json.dumps(run))
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        found = made["provenance"]
        self.assertEqual([found[name] for name in ("generator_version", "tool_sha256", "model_digest",
                                                   "binaries_sha256", "prompts_sha256")], [None] * 5)
        self.assertIn(report.NO_MODEL_DIGEST, made["notices"])
        self.assertIn("- tool: unknown", report.markdown(made))
