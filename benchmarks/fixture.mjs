import { createServer } from 'node:http';
import { Buffer } from 'node:buffer';
import { stdout } from 'node:process';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';

const block = Buffer.alloc(256 * 1024, 0x5a);
async function* source(size) {
  while (size > 0) {
    const count = Math.min(size, block.length);
    yield block.subarray(0, count);
    size -= count;
  }
}

const server = createServer(async (request, response) => {
  const size = Number(request.url.slice(1));
  if (!Number.isSafeInteger(size) || size < 0 || !['GET', 'HEAD'].includes(request.method)) {
    response.writeHead(400).end();
    return;
  }
  response.writeHead(200, { 'Content-Length': size, 'Accept-Ranges': 'none' });
  if (request.method === 'HEAD') return response.end();
  try {
    await pipeline(Readable.from(source(size), { objectMode: false }), response);
  } catch {
    response.destroy();
  }
});
server.maxConnections = 2;
server.setTimeout(30000, (socket) => socket.destroy());
server.listen(0, '127.0.0.1', () => stdout.write(String(server.address().port) + '\n'));
