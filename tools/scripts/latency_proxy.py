"""A TCP proxy on 127.0.0.1 that delays every chunk of bytes in each direction (a lossless, ordered link with latency and jitter).

    python -I tools/scripts/latency_proxy.py --listen 25570 --target 127.0.0.1 25565 --delay-ms 100 --jitter-ms 5

`--delay-ms` is per direction (round trip = twice). Each chunk is delivered at (its arrival + delay + a random 0..jitter), never before the
chunk ahead of it (TCP keeps the order). From Python: `LatencyProxy(listen_port, target_port, delay_ms, jitter_ms).start()` / `.stop()`.
"""
import argparse
import asyncio
import random
import threading
import time


class LatencyProxy:
    def __init__(self, listen_port, target_port, delay_ms=0.0, jitter_ms=0.0, target_host="127.0.0.1", seed=1):
        self.listen_port, self.target_port, self.target_host = listen_port, target_port, target_host
        self.delay, self.jitter = delay_ms / 1000.0, jitter_ms / 1000.0
        self.rng = random.Random(seed)
        self.loop = None
        self.thread = None
        self.server = None
        self.ready = threading.Event()
        self.bytes = [0, 0]  # client -> server, server -> client

    async def _pipe(self, reader, writer, index):
        queue = asyncio.Queue()

        async def pump():
            last = 0.0
            try:
                while True:
                    data = await reader.read(65536)
                    due = time.monotonic() + self.delay + self.rng.random() * self.jitter
                    due = max(due, last)
                    last = due
                    await queue.put((due, data))
                    if not data:
                        return
            except (ConnectionError, OSError):
                await queue.put((last, b""))

        task = asyncio.ensure_future(pump())
        try:
            while True:
                due, data = await queue.get()
                wait = due - time.monotonic()
                if wait > 0:
                    await asyncio.sleep(wait)
                if not data:
                    break
                self.bytes[index] += len(data)
                writer.write(data)
                await writer.drain()
        except (ConnectionError, OSError):
            pass
        finally:
            task.cancel()
            try:
                writer.close()
            except OSError:
                pass

    async def _client(self, reader, writer):
        try:
            sreader, swriter = await asyncio.open_connection(self.target_host, self.target_port)
        except OSError:
            writer.close()
            return
        await asyncio.gather(self._pipe(reader, swriter, 0), self._pipe(sreader, writer, 1))

    async def _main(self):
        self.server = await asyncio.start_server(self._client, "127.0.0.1", self.listen_port)
        self.ready.set()
        async with self.server:
            await self.server.serve_forever()

    def _run(self):
        self.loop = asyncio.new_event_loop()
        asyncio.set_event_loop(self.loop)
        try:
            self.loop.run_until_complete(self._main())
        except asyncio.CancelledError:
            pass

    def start(self):
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()
        self.ready.wait(10)
        return self

    def stop(self):
        if self.loop is not None:
            self.loop.call_soon_threadsafe(lambda: [t.cancel() for t in asyncio.all_tasks(self.loop)])
        if self.thread is not None:
            self.thread.join(5)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--listen", type=int, required=True)
    ap.add_argument("--target", nargs=2, metavar=("HOST", "PORT"), required=True)
    ap.add_argument("--delay-ms", type=float, default=0.0)
    ap.add_argument("--jitter-ms", type=float, default=0.0)
    a = ap.parse_args()
    p = LatencyProxy(a.listen, int(a.target[1]), a.delay_ms, a.jitter_ms, a.target[0]).start()
    try:
        while True:
            time.sleep(3600)
    except KeyboardInterrupt:
        p.stop()


if __name__ == "__main__":
    main()
