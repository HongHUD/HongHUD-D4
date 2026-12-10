import concurrent.futures
from pathlib import Path
import tempfile
import unittest

from origin import byte_range, reserve


class DownloadTests(unittest.TestCase):
    def test_resume_and_invalid_ranges(self):
        self.assertEqual(byte_range("bytes=10-",20),(10,19))
        self.assertEqual(byte_range("bytes=0-2",20),(0,2))
        for invalid in ("bytes=20-","bytes=10-2","bytes=0-2,4-8","items=1-2"):
            with self.assertRaises(ValueError):
                byte_range(invalid,20)

    def test_concurrent_reservations_and_resume_after_denial(self):
        with tempfile.TemporaryDirectory() as folder:
            db = Path(folder)/"quota.sqlite"
            with concurrent.futures.ThreadPoolExecutor(8) as pool:
                accepted=list(pool.map(lambda _: reserve(db,"a",10,(50,120,150)), range(12)))
            self.assertEqual(sum(accepted),5)
            self.assertFalse(reserve(db,"b",71,(100,120,150)))
            self.assertTrue(reserve(db,"b",70,(100,120,150)))
            self.assertFalse(reserve(db,"c",1,(100,120,150)))
            self.assertFalse(reserve(db,"c",31,(100,200,150)))
            self.assertTrue(reserve(db,"c",30,(100,200,150)))


    def test_http_limit_retry_and_resume(self):
        import http.client
        from http.server import HTTPServer
        import threading
        from unittest.mock import patch
        import origin

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root/"packages").mkdir()
            route = "/updates/packages/"+"a"*64+".zip"
            (root/route.removeprefix("/updates/")).write_bytes(b"abcdefghij")
            with patch.object(origin,"ROOT",root), patch.object(origin,"DB",root/"usage.db"), patch.object(
                origin,"reserve",lambda db,client,size: reserve(db,client,size,(6,20,20))
            ), HTTPServer(("127.0.0.1",0),origin.Handler) as server:
                thread = threading.Thread(target=server.serve_forever)
                thread.start()
                try:
                    def get(headers):
                        conn = http.client.HTTPConnection(*server.server_address)
                        try:
                            conn.request("GET",route,headers=headers)
                            response = conn.getresponse()
                            return response.status,response.read()
                        finally:
                            conn.close()
                    self.assertEqual(get({})[0],429)
                    self.assertEqual(get({"Range":"bytes=4-"}),(206,b"efghij"))
                    self.assertEqual(get({"Range":"bytes=9-"})[0],429)
                finally:
                    server.shutdown()
                    thread.join()
