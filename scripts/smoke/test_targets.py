from __future__ import annotations

import unittest

from scripts.smoke import targets


class TargetsTest(unittest.TestCase):
    def test_arch_uefi_has_default_markers_and_timeout(self) -> None:
        self.assertIn(("arch", "uefi"), targets.DEFAULT_IDEAL_MARKERS)
        self.assertEqual(targets.default_timeout("arch", "uefi", "x86_64"), 480)


if __name__ == "__main__":
    unittest.main()
