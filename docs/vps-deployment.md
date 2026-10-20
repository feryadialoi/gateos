# VPS Deployment (nginx edition)

Target: `https://gateos.feryadi.dev` on one VPS, deployed by GitHub Actions
(`push` to `main` builds images into GHCR, then SSH + compose up).

Standing rule on this project: **stable addresses everywhere**. IP is
`127.0.0.1` (never `localhost`), ports are `8180` (server) and `4300` (web)
in both development and production.

## Step 0 - Values to fill

```
VPS_IP   = your server IP
DOMAIN   = gateos.feryadi.dev
VPS_USER = your existing login on the VPS (root or ubuntu)
PAT      = generated in step 3
```

## Step 1 - VPS: Docker + deploy user

From the Mac: `ssh $VPS_USER@$VPS_IP`

```bash
curl -fsSL https://get.docker.com | sh
sudo useradd -m -s /bin/bash deploy
sudo passwd deploy        # type a new password twice; used once in step 4
sudo usermod -aG docker deploy
sudo mkdir -p /opt/gateos && sudo chown deploy:deploy /opt/gateos
exit
```

## Step 2 - Mac: deploy SSH key

```bash
ssh-keygen -t ed25519 -f ~/.ssh/gateos_deploy -N ""
ssh-copy-id -i ~/.ssh/gateos_deploy.pub deploy@$VPS_IP   # enter the password once
ssh -i ~/.ssh/gateos_deploy deploy@$VPS_IP whoami        # must print: deploy
```

## Step 3 - GitHub PAT

GitHub → avatar → Settings → Developer settings → Personal access tokens →
Tokens (classic) → Generate new token (classic), scopes **repo** +
**read:packages** → copy = `$PAT`.

## Step 4 - VPS: clone + production .env

```bash
ssh -i ~/.ssh/gateos_deploy deploy@$VPS_IP
export PAT=<paste>
sudo -u deploy sh -c 'git clone https://feryadialoi:'"$PAT"'@github.com/feryadialoi/gateos.git /opt/gateos'
cd /opt/gateos
cat > .env <<EOF
POSTGRES_PASSWORD=$(openssl rand -hex 16)
GATEOS_BROWSER_BASE_URL=https://gateos.feryadi.dev
GATEOS_PUBLIC_MCP_BASE_URL=https://gateos.feryadi.dev
GATEOS_GOOGLE_CLIENT_ID=<client id>
GATEOS_GOOGLE_CLIENT_SECRET=<client secret>
GATEOS_ENCRYPTION_KEY=$(openssl rand -base64 32)
GATEOS_ALLOWED_ORIGINS=https://gateos.feryadi.dev
EOF
chmod 600 .env
```

`$(openssl ...)` stays as-is: the shell expands it on paste. Verify with
`grep PASSWORD .env` (random output, not the word openssl).

## Step 5 - Google OAuth

Google Cloud Console → APIs & Services → Credentials → OAuth client
(Web application) → Authorized redirect URI:
`https://gateos.feryadi.dev/auth/google/callback` → put ID + secret in
`/opt/gateos/.env`.

## About the database (no manual step)

None needed. The `postgres:18-alpine` container creates the user `gateos` and
database `gateos` on first boot from `.env` (`POSTGRES_USER`/`POSTGRES_DB`
default to `gateos`; password = the generated `POSTGRES_PASSWORD`). The server
reaches it on the internal docker network at `postgres:5432` via
`GATEOS_DATABASE_URL`; there is no public DB port. All tables are created by
boot-time migrations; data lives in the `postgres-data` volume across
redeploys. Backup = plain `pg_dump` of that container.

## Step 6 - DNS + nginx + TLS

**DNS**: A record `gateos` → `$VPS_IP`; check: `dig +short gateos.feryadi.dev`.

**Site config**: `sudo nano /etc/nginx/sites-available/gateos`, paste:

```nginx
server {
  listen 80;
  server_name gateos.feryadi.dev;

  location /mcp {
    proxy_pass http://127.0.0.1:8180;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_buffering off;
    proxy_read_timeout 300s;
  }
  location /.well-known/ {
    proxy_pass http://127.0.0.1:8180;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
  }
  location /oauth/ {
    proxy_pass http://127.0.0.1:8180;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
  }
  location / {
    proxy_pass http://127.0.0.1:4300;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
  }
}
```

Enable + test + reload:

```bash
sudo ln -sf /etc/nginx/sites-available/gateos /etc/nginx/sites-enabled/gateos
sudo rm -f /etc/nginx/sites-enabled/default
sudo nginx -t && sudo systemctl reload nginx
```

**TLS**: after DNS is live:

```bash
sudo apt-get install -y certbot python3-certbot-nginx
sudo certbot --nginx -d gateos.feryadi.dev   # choose Redirect
sudo certbot renew --dry-run
```

## Step 7 - GitHub secrets

Repo → Settings → Secrets and variables → Actions:

| name | value |
|---|---|
| `VPS_HOST` | `$VPS_IP` |
| `VPS_USER` | `deploy` |
| `VPS_SSH_KEY` | full `cat ~/.ssh/gateos_deploy` output |
| `VPS_GHCR_TOKEN` | `$PAT` |

## Step 8 - Deploy + verify

Every push to `main` deploys. Green run at
https://github.com/feryadialoi/gateos/actions or re-run the latest failed run.
Then:

```bash
curl -fsS https://gateos.feryadi.dev/healthz   # ok
```

Open `https://gateos.feryadi.dev/login` → Google sign-in → dashboard.
