"""render_rig.py's --rigs: the rigs named, in a fixed order, and nothing else.

    python -I -m unittest discover -s tools/recon -p 'test_render_rig.py'
"""

from __future__ import annotations

import unittest

import render_rig


class RigNames(unittest.TestCase):
    def test_both_rigs_by_default_in_a_fixed_order(self):
        self.assertEqual(render_rig.rig_names("robot,person"), ("robot", "person"))
        self.assertEqual(render_rig.rig_names("person, robot"), ("robot", "person"))

    def test_the_robot_rig_alone(self):
        self.assertEqual(render_rig.rig_names("robot"), ("robot",))

    def test_an_unknown_or_empty_name_is_an_error(self):
        for spec in ("robot,drone", "", "robot,"):
            with self.assertRaises(SystemExit):
                render_rig.rig_names(spec)


if __name__ == "__main__":
    unittest.main()
