"""The server probe must reject empty, truncated, wrong or failed replies."""
import json
import unittest

from audit_servers import validate


class ServerReplies(unittest.TestCase):
    def test_two_responses_and_warmup(self):
        rows = [[n, str(n * 7)] for n in range(501, 551)]
        good = '{"exit":0}\n' + json.dumps({"rows": rows}) + "\n"
        self.assertEqual([s["warmup"] for s in validate(good * 2, 1)], [True, False])
        for other in ("", good * 2, '{"exit":1}', '{"exit":0}{"rows":[]}',
                      good.replace("3507", "3510")):
            with self.subTest(output=other[:30]), self.assertRaises(ValueError):
                validate(good + other, 1)
