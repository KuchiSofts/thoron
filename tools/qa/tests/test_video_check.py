# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The video check's own judgement; playing the clips needs a build and ffmpeg."""
import unittest

from tools.qa import video_check as vc


class JudgeTests(unittest.TestCase):
    def test_a_clip_that_plays_to_its_end_and_drops_little_passes(self):
        self.assertEqual(vc.problems({"a.mp4": {"how": "ended", "frames": 240, "dropped": 1},
                                      "tone.mp3": {"how": "ended", "frames": None, "dropped": None}}), [])

    def test_an_error_a_stall_and_dropped_frames_fail(self):
        found = vc.problems({"a.mp4": {"how": "error", "error": "DEMUXER_ERROR_NO_SUPPORTED_STREAMS"},
                             "b.webm": {"how": "timeout", "error": ""},
                             "c.mp4": {"how": "ended", "frames": 240, "dropped": 12}})
        self.assertEqual(len(found), 3)
        self.assertIn("DEMUXER_ERROR_NO_SUPPORTED_STREAMS", found[0])
        self.assertIn("dropped 12 of 240 frames (5.0 %)", found[2])

    def test_every_format_the_page_promises_is_in_the_check(self):
        names = set(vc.CLIPS) | set(vc.AUDIO) | set(vc.FOUR_K)
        for part in ("h264", "hevc", "hevc10", "av1", "vp9", "vp9-10bit", "vp8", ".mp3", ".flac", "opus", "vorbis",
                     ".m4a", ".wav", "4k60"):
            self.assertTrue(any(part in n for n in names), part)
        self.assertTrue(set(vc.MSE) <= set(vc.CLIPS))


if __name__ == "__main__":
    unittest.main()
