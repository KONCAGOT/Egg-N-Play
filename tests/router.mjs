// A pretend router that speaks UPnP on this PC only. Prints "<udp address> <http address>".
// GET /__/set?ip=…&mode=… changes it (mode: ok, forever, no, silent, busy) and GET /__/doors says what is open.
import dgram from 'node:dgram'; import http from 'node:http';
const s = { ip: '203.0.113.7', mode: 'ok', doors: {}, log: [] }, T = 'urn:schemas-upnp-org:service:WANIPConnection:1';
const pick = (b, k) => new RegExp(`<${k}>([^<]*)</${k}>`).exec(b)?.[1] ?? '';
const soap = (x) => `<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body>${x}</s:Body></s:Envelope>`;
const fault = (n) => [500, soap(`<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0"><errorCode>${n}</errorCode><errorDescription>x</errorDescription></UPnPError></detail></s:Fault>`)];
const good = (a, x = '') => [200, soap(`<u:${a}Response xmlns:u="${T}">${x}</u:${a}Response>`)];
function control(b) {
  const a = /<[um]:(\w+)/.exec(b)?.[1]; s.log.push(a);
  if (a === 'GetExternalIPAddress') return good(a, `<NewExternalIPAddress>${s.ip}</NewExternalIPAddress>`);
  const port = pick(b, 'NewExternalPort');
  if (a === 'DeletePortMapping') { if (!s.doors[port]) return fault(714); delete s.doors[port]; return good(a); }
  if (a !== 'AddPortMapping') return fault(401);
  const lease = Number(pick(b, 'NewLeaseDuration'));
  if (s.mode === 'no') return fault(606);
  if (s.mode === 'forever' && lease) return fault(725);
  if (s.mode === 'busy' && port === String(s.taken ?? pick(b, 'NewInternalPort'))) return fault(718);
  s.doors[port] = { to: `${pick(b, 'NewInternalClient')}:${pick(b, 'NewInternalPort')}`, lease, proto: pick(b, 'NewProtocol'), name: pick(b, 'NewPortMappingDescription') };
  return good(a);
}
const args = (n, io) => `<action><name>${n}</name><argumentList>${io.map((x) => `<argument><name>${x}</name><direction>in</direction></argument>`).join('')}</argumentList></action>`;
const web = http.createServer((q, r) => {
  const u = new URL(q.url, 'http://x'); let b = '';
  q.on('data', (d) => (b += d)).on('end', () => {
    if (u.pathname === '/__/set') { for (const [k, v] of u.searchParams) s[k] = v; r.end('{}'); return; }
    if (u.pathname === '/__/doors') { r.end(JSON.stringify({ doors: s.doors, log: s.log })); return; }
    if (u.pathname === '/desc.xml') { r.end(`<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device><deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType><deviceList><device><deviceType>urn:schemas-upnp-org:device:WANDevice:1</deviceType><deviceList><device><deviceType>urn:schemas-upnp-org:device:WANConnectionDevice:1</deviceType><serviceList><service><serviceType>${T}</serviceType><serviceId>urn:upnp-org:serviceId:WANIPConn1</serviceId><controlURL>/ctl</controlURL><eventSubURL>/evt</eventSubURL><SCPDURL>/scpd.xml</SCPDURL></service></serviceList></device></deviceList></device></deviceList></device></root>`); return; }
    if (u.pathname === '/scpd.xml') { r.end(`<?xml version="1.0"?><scpd xmlns="urn:schemas-upnp-org:service-1-0"><actionList>${args('GetExternalIPAddress', [])}${args('AddPortMapping', ['NewRemoteHost', 'NewExternalPort', 'NewProtocol', 'NewInternalPort', 'NewInternalClient', 'NewEnabled', 'NewPortMappingDescription', 'NewLeaseDuration'])}${args('DeletePortMapping', ['NewRemoteHost', 'NewExternalPort', 'NewProtocol'])}</actionList></scpd>`); return; }
    const [code, text] = u.pathname === '/ctl' ? control(b) : [404, '']; r.writeHead(code, { 'content-type': 'text/xml' }); r.end(text);
  });
});
const udp = dgram.createSocket('udp4');
udp.on('message', (m, from) => { if (s.mode !== 'silent' && /M-SEARCH/.test(m)) udp.send(`HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\nUSN: uuid:x\r\nLOCATION: http://127.0.0.1:${web.address().port}/desc.xml\r\n\r\n`, from.port, from.address); });
web.listen(0, '127.0.0.1', () => udp.bind(0, '127.0.0.1', () => console.log(`127.0.0.1:${udp.address().port} http://127.0.0.1:${web.address().port}`)));
if (process.argv.includes('--with-stdin')) process.stdin.on('end', () => process.exit()).resume();
