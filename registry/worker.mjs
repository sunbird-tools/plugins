// The registry branch holds only the signed index and immutable public files.
const origin = 'https://raw.githubusercontent.com/sunbird-tools/plugins/registry';
const artifact = /^\/[a-z][a-z0-9-]{0,63}\/\d+\.\d+\.\d+\/(plugin\.wasm|manifest\.json|[a-z0-9_-]+\.(so|dll|dylib))$/;

export default {
  async fetch(request) {
    if (!['GET', 'HEAD'].includes(request.method)) return new Response(null, { status: 405 });
    const path = new URL(request.url).pathname;
    const index = path === '/' || path === '/index.json';
    if (!index && !artifact.test(path)) return new Response(null, {status: 404});
    const upstream = await fetch(origin + (index ? '/index.json' : path), {
      method: request.method, redirect: 'manual',
      cf: { cacheEverything: true, cacheTtlByStatus: { '200': index ? 30 : 86400, '400-599': -1 } },
    });
    if (!upstream.ok) return new Response(null, {status: upstream.status});
    return new Response(upstream.body, { headers: {
      'Access-Control-Allow-Origin': '*',
      'Content-Type': index || path.endsWith('.json') ? 'application/json' :
        path.endsWith('.wasm') ? 'application/wasm' : 'application/octet-stream',
      'X-Content-Type-Options': 'nosniff',
      'Cache-Control': index ? 'public, max-age=30' : 'public, max-age=31536000, immutable',
    }});
  },
};
