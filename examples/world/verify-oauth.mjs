// Run after cargo build -p frustum-server and npm run world. Each deployment
// has a new database, token file and editor, just as on ephemeral storage.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { request } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const issuer = 'https://frustum.oo7.dk';
const resource = issuer + '/mcp';
const metadata = issuer + '/.well-known/oauth-protected-resource/mcp';
const discovery = issuer + '/.well-known/oauth-authorization-server';
const redirect_uri = 'https://chatgpt.com/connector_platform_oauth_redirect';
const scope = 'mcp offline_access';
const secret = () => randomBytes(32).toString('hex');
const admin = secret(), key = secret();
let port;

async function deployment(signingKey, check, token = admin) {
  const dir = await mkdtemp(join(tmpdir(), 'frustum-oauth-'));
  const env = {...process.env, FRUSTUM_MCP_TOKEN:token, FRUSTUM_OAUTH_ISSUER:issuer};
  if (signingKey) env.FRUSTUM_OAUTH_SIGNING_KEY = signingKey;
  else delete env.FRUSTUM_OAUTH_SIGNING_KEY;
  const server = spawn('target/debug/frustum-server', ['--bind','127.0.0.1:0',
    '--db',join(dir,'world.sqlite3'),'--token-file',join(dir,'live.token')], {
    stdio:['ignore','pipe','inherit'],env,
  });
  try {
    const lines = createInterface({input:server.stdout});
    const [line] = await once(lines,'line',{signal:AbortSignal.timeout(10000)});
    lines.close();
    port = Number(line.match(/^Frustum listening on http:\/\/127\.0\.0\.1:(\d+)$/)[1]);
    return await check();
  } finally {
    if (server.exitCode === null && server.signalCode === null) {
      const exited = once(server,'exit',{signal:AbortSignal.timeout(5000)});
      server.kill();
      await exited;
    }
    await rm(dir,{recursive:true,force:true});
  }
}

// Simulate the TLS reverse proxy. Always dial loopback, never follow redirects.
function send(endpoint, body, headers = {}) {
  const url = new URL(endpoint);
  assert.equal(url.origin,issuer);
  const form = body instanceof URLSearchParams;
  if (body) headers['content-type'] = form ? 'application/x-www-form-urlencoded' : 'application/json';
  return new Promise((resolve,reject) => {
    const req = request({
      hostname:'127.0.0.1', port, path:url.pathname+url.search, method:body ? 'POST' : 'GET',
      headers:{host:url.host,...headers}, signal:AbortSignal.timeout(5000),
    }, async res => {
      try {
        res.setEncoding('utf8');
        let text = '';
        for await (const chunk of res) text += chunk;
        assert.ok(!text.includes(admin) && !text.includes(key));
        resolve({status:res.statusCode,headers:res.headers,text});
      } catch (error) { reject(error); }
    });
    req.on('error',reject);
    req.end(form ? body.toString() : JSON.stringify(body));
  });
}

function json(response, status = 200) {
  assert.equal(response.status,status);
  return JSON.parse(response.text);
}

async function ping(bearer, status = 200) {
  const response = await send(resource,{jsonrpc:'2.0',id:1,method:'ping'},{
    accept:'application/json, text/event-stream','mcp-protocol-version':'2025-11-25',
    ...(bearer ? {authorization:'Bearer '+bearer} : {}),
  });
  assert.equal(response.status,status);
  if (status === 200) assert.deepEqual(json(response).result,{});
  return response.headers['www-authenticate'];
}

let endpoints, client;
async function register(method = 'client_secret_post') {
  const challenge = await ping(null,401);
  assert.ok(challenge.includes('resource_metadata="'+metadata+'"'));
  const protectedInfo = json(await send(metadata));
  assert.equal(protectedInfo.resource,resource);
  assert.deepEqual(protectedInfo.authorization_servers,[issuer]);
  endpoints = json(await send(discovery));
  assert.equal(endpoints.issuer,issuer);
  assert.equal(endpoints.authorization_response_iss_parameter_supported,true);
  assert.deepEqual(endpoints.code_challenge_methods_supported,['S256']);
  assert.ok(endpoints.grant_types_supported.includes('refresh_token'));
  const registration = {
    redirect_uris:[redirect_uri], grant_types:['authorization_code','refresh_token'],
    response_types:['code'], token_endpoint_auth_method:method, scope,
  };
  const invalid = await send(endpoints.registration_endpoint,{
    ...registration,redirect_uris:['https://example.org/callback'],
  });
  assert.equal(invalid.status,400);
  const unsupported = await send(endpoints.registration_endpoint,{
    ...registration,token_endpoint_auth_method:'none',
  });
  assert.equal(unsupported.status,400);
  const registered = json(await send(endpoints.registration_endpoint,registration),201);
  assert.ok(registered.client_id && registered.client_secret);
  client = {client_id:registered.client_id,client_secret:registered.client_secret};
}

async function authorize({decision = 'allow', origin = issuer, token = admin, tamper = false} = {}) {
  const state = secret()+'+/=';
  const code_verifier = secret();
  const code_challenge = createHash('sha256').update(code_verifier).digest('base64url');
  const params = {
    response_type:'code',client_id:client.client_id,resource,scope,state,redirect_uri,
    code_challenge,code_challenge_method:'S256',
  };
  const endpoint = endpoints.authorization_endpoint;
  const url = options => endpoint+'?'+new URLSearchParams({...params,...options});
  const wrongRedirect = await send(url({redirect_uri:redirect_uri+'/different'}));
  assert.equal(wrongRedirect.status,400);
  assert.equal(wrongRedirect.headers.location,undefined);
  const plain = await send(url({code_challenge_method:'plain'}));
  assert.equal(plain.status,303);
  assert.equal(new URL(plain.headers.location).searchParams.get('error'),'invalid_request');
  const form = await send(url({}));
  assert.equal(form.status,200);
  assert.match(form.headers['cache-control'],/no-store/);
  assert.equal(form.headers['x-frame-options'],'DENY');
  assert.ok(!form.text.includes(client.client_secret));
  const field = form.text.match(/<input\b[^>]*\bname="request"[^>]*>/i)?.[0];
  const request = field?.match(/\bvalue="([^"]+)"/i)?.[1];
  assert.ok(request,'Missing hidden authorization request');
  const response = await send(endpoint,new URLSearchParams({
    request:tamper ? request+'x' : request,decision,token,
  }),{origin});
  if (tamper || origin !== issuer || (decision === 'allow' && token !== admin)) {
    assert.ok(response.status >= 400 && response.status < 500);
    assert.equal(response.headers.location,undefined);
    return;
  }
  assert.equal(response.status,303);
  const callback = new URL(response.headers.location);
  assert.equal(callback.origin+callback.pathname,redirect_uri);
  assert.equal(callback.searchParams.get('iss'),issuer);
  assert.equal(callback.searchParams.get('state'),state);
  const code = callback.searchParams.get('code');
  if (decision === 'deny') {
    assert.equal(callback.searchParams.get('error'),'access_denied');
    assert.equal(code,null);
    return;
  }
  assert.ok(code);
  return {grant_type:'authorization_code',code,code_verifier,redirect_uri};
}

const exchange = grant => send(endpoints.token_endpoint,new URLSearchParams({...client,resource,...grant}));
const refresh = refresh_token => ({grant_type:'refresh_token',refresh_token});
async function reject(grant) {
  const result = await exchange(grant);
  assert.ok([400,401].includes(result.status),'Invalid grant or client was accepted');
  assert.ok(JSON.parse(result.text).error);
}

async function issue(grant) {
  const response = await exchange(grant);
  const tokens = json(response);
  assert.match(response.headers['cache-control'],/no-store/);
  assert.equal(tokens.token_type.toLowerCase(),'bearer');
  assert.ok(tokens.access_token && tokens.expires_in > 0);
  await ping(tokens.access_token);
  return tokens;
}

await deployment(key,async () => {
  assert.equal((await send(discovery)).status,404);
  assert.equal((await send(resource)).status,404);
},'');

await deployment(null,async () => {
  await ping(admin);
  assert.ok(!(await ping(null,401)).includes('resource_metadata'));
  assert.equal((await send(discovery)).status,404);
});

const issued = await deployment(key,async () => {
  await ping(admin);
  await register();
  await authorize({tamper:true});
  await authorize({decision:'deny',token:''});
  await authorize({origin:'https://example.org'});
  await authorize({token:secret()});
  await reject({...await authorize(),code_verifier:secret()});
  await reject({...await authorize(),redirect_uri:redirect_uri+'/different'});
  const grant = await authorize();
  const tokens = await issue(grant);
  assert.equal(tokens.expires_in,900);
  await reject(grant); // A code must be single-use even for its original client.
  assert.ok(tokens.refresh_token);
  await ping(tokens.refresh_token,401);
  await ping(tokens.access_token+'x',401);
  await reject(refresh(tokens.access_token));
  await reject({...refresh(tokens.refresh_token),resource:issuer+'/other'});
  await reject({...refresh(tokens.refresh_token),client_secret:secret()});
  const postClient = client;
  await register('client_secret_basic');
  const {client_id,client_secret} = client;
  const auth = 'Basic '+Buffer.from(client_id+':'+client_secret).toString('base64');
  const basic = grant => send(endpoints.token_endpoint,new URLSearchParams({resource,...grant}),
    {authorization:auth});
  const basicGrant = await authorize();
  await reject(basicGrant); // Wrong authentication method for this client.
  const second = json(await basic(basicGrant));
  await ping(second.access_token);
  assert.equal((await basic(refresh(tokens.refresh_token))).status,400);
  await ping(json(await basic(refresh(second.refresh_token))).access_token);
  client = postClient;
  console.log('OAuth discovery, consent, S256, code replay protection and token separation passed.');
  return tokens;
});

const renewed = await deployment(key,async () => {
  await ping(issued.access_token);
  const tokens = await issue(refresh(issued.refresh_token));
  const inspected = await send(resource,{
    jsonrpc:'2.0',id:2,method:'tools/call',params:{name:'inspect_live_world',arguments:{}},
  },{
    accept:'application/json, text/event-stream','mcp-protocol-version':'2025-11-25',
    authorization:'Bearer '+tokens.access_token,
  });
  assert.ok(Number.isInteger(json(inspected).result.structuredContent.revision));
  console.log('Access, client registration and refresh survived replacement with empty storage.');
  return tokens;
});

await deployment(secret(),async () => {
  await ping(admin);
  await ping(issued.access_token,401);
  await ping(renewed.access_token,401);
  await reject(refresh(renewed.refresh_token ?? issued.refresh_token));
  console.log('Rotating the signing key invalidated OAuth credentials and preserved admin access.');
});
