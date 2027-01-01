"""Offline checks for the release replay. No Hermes, model or companion needed."""

import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import replay  # noqa: E402


class Evening(unittest.TestCase):
    def test_shared_month_does_not_date_each_event(self):
        lines = [
            "Easy talk over two evenings, on 6 and 7 March — bicycle brakes, a cousin called Nils, a pottery class.",
            "March 6 and 7: pottery and bicycle brakes.",
            "On the 6th and 7th of March they talked about brakes and pottery.",
            "They fitted brake pads on 6 March and signed up for pottery.",
        ]
        mismatches = [
            "They talked on 6 and 7 March, but Nils moved in on 7 March.",
            "On March 6 and 7 they chatted about pottery, which they signed up for on March 6.",
            "They replaced their brakes on 6 and 7 March, both times before lunch.",
            "On 6 and 7 March they talked about pottery and fitted the brakes on 7 March.",
            "They discussed the brakes on 16 and 7 March.",
            "On 7 March they went to the shop and fitted the brake pads.",
            "They signed up for pottery on 6 March.",
        ]
        with patch.object(replay, "Companion") as companion:
            companion.return_value.kept.return_value = ["#1 [episode]", *lines, *mismatches]
            result = replay.evening(None, None)
        self.assertEqual([line for kind, line in result["wrong"] if kind == "DAY"], mismatches)
