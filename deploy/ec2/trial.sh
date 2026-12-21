#!/usr/bin/env bash
# Laptop-side client for one developer's dedicated launch stack.
set -euo pipefail
umask 077
export AWS_REGION=eu-west-1 AWS_PAGER=""
state=${EDGEFORAGER_TRIAL_DIR:-"$HOME/.local/state/edgeforager/ec2"}
root=$(cd "$(dirname "$0")/../.." && pwd)
port=${EDGEFORAGER_PORT:-18895}
usage() {
  cat <<'HELP'
trial.sh start LAUNCHER ARCHIVE    Launch once and open the public dashboard
trial.sh dashboard                 Reconnect to the same trial
trial.sh shell                     Open a shell as developer
trial.sh probe                     Billable synthetic Ergo test
trial.sh scan                      Billable live scan with the saved public plan
trial.sh phone-test                Send one test via this computer's paired owner chat after a verified scan
trial.sh pair                      Pair a NEW dedicated Telegram bot on the temporary host
trial.sh terminate                 Terminate this instance and discard trial state
HELP
}
action=${1:-help}
case "$action" in
  start|dashboard|shell|probe|scan|phone-test|pair|terminate) ;;
  *) usage; exit 2 ;;
esac
[[ "$port" =~ ^[1-9][0-9]{0,4}$ && "$port" -le 65535 ]] || { echo 'Invalid EDGEFORAGER_PORT.' >&2; exit 2; }
for tool in aws jq; do command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }; done
if [[ "$action" != terminate ]]; then
  for tool in ssh ssh-keygen openssl session-manager-plugin; do
    command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }
  done
fi
if [[ "$action" == start ]]; then
  [[ $# == 3 ]] || { usage; exit 2; }
  archive=$3
  [[ -r "$archive" && -r "$archive.sha256" ]] || { echo "Place the archive and .sha256 together." >&2; exit 1; }
  if command -v sha256sum >/dev/null; then sum=(sha256sum); else sum=(shasum -a 256); fi
  [[ "$("${sum[@]}" "$archive" | awk '{print $1}')" == "$(awk 'NR==1{print $1}' "$archive.sha256")" ]] || { echo 'Package checksum mismatch.' >&2; exit 1; }
  mkdir -p "$state"
  if [[ ! -e "$state/request" ]]; then
    printf '%s\n' "$2" > "$state/launcher"
    openssl rand -hex 16 > "$state/request"
  fi
  [[ "$(cat "$state/launcher")" == "$2" ]] || { echo 'Terminate your other trial first.' >&2; exit 1; }
  if [[ ! -s "$state/host" ]]; then
    echo 'Launching a temporary EC2 instance in Ireland. Compute, storage and networking can incur charges.'
    aws lambda invoke --function-name "$2" --cli-binary-format raw-in-base64-out \
      --payload "$(jq -nc --arg id "$(cat "$state/request")" '{request:$id}')" "$state/result" >/dev/null
    jq -e '.instance and .zone' "$state/result" >/dev/null || { jq -r '.errorMessage' "$state/result" >&2; exit 1; }
    mv "$state/result" "$state/host"
  fi
fi
[[ -s "$state/host" ]] || { echo 'No active trial. Run trial.sh start first.' >&2; exit 1; }
iid=$(jq -er '.instance' "$state/host")
zone=$(jq -er '.zone' "$state/host")
[[ "$iid" =~ ^i-[0-9a-f]+$ && "$zone" =~ ^eu-west-1[a-z]$ ]] || exit 1
echo "Trial $iid in $zone" >&2
if [[ "$action" == terminate ]]; then
  if ! aws ec2 terminate-instances --instance-ids "$iid" --query 'TerminatingInstances[0].CurrentState.Name' --output text 2>"$state/terminate-error"; then
    if ! grep -q 'InvalidInstanceID.NotFound' "$state/terminate-error"; then
      cat "$state/terminate-error" >&2
      exit 1
    fi
    echo "The instance is no longer visible. Verify the original account and region before discarding trial state." >&2
    exit 1
  fi
  for f in host result launcher request key key.pub known_hosts ssh-error terminate-error phone-attempt; do rm -f -- "$state/$f"; done
  exit 0
fi
if [[ ! -e "$state/key" ]]; then ssh-keygen -q -t ed25519 -N '' -f "$state/key"; fi
remote() {
  aws ec2-instance-connect send-ssh-public-key --instance-id "$iid" --availability-zone "$zone" \
    --instance-os-user developer --ssh-public-key "file://$state/key.pub" --query Success --output text | grep -q True || return 1
  ssh -F /dev/null -o ConnectTimeout=20 -o BatchMode=yes -o IdentitiesOnly=yes -i "$state/key" \
    -o "UserKnownHostsFile=$state/known_hosts" -o StrictHostKeyChecking=accept-new \
    -o 'ProxyCommand=aws ssm start-session --target %h --document-name AWS-StartSSHSession --parameters portNumber=%p' \
    -o ExitOnForwardFailure=yes "$@"
}
host="developer@$iid"
if [[ "$action" == start ]]; then
  echo 'Waiting for SSH and the developer login…'
  for i in {1..30}; do
    if remote "$host" 'id -nG | grep -qw kvm' 2>"$state/ssh-error"; then break; fi
    if (( i == 30 )); then cat "$state/ssh-error" >&2; exit 1; fi
    sleep 4
  done
  echo 'Installing the verified package and checking AWS identity…'
  echo 'If startup fails, repeat start to resume or run trial.sh terminate to remove this trial.'
  remote "$host" 'set -e
    if test ! -e "$HOME/edgeforager"; then
      tmp=$(mktemp -d "$HOME/.trial.XXXXXXXX")
      tar xzf - -C "$tmp"
      mv "$tmp/edgeforager" "$HOME/edgeforager"
      rmdir "$tmp"
    else
      cat >/dev/null
    fi
    cd "$HOME/edgeforager"
    ./deploy/ec2/developer.sh
    if ! command -v aws >/dev/null; then cloud-init status --wait || true; fi
    aws sts get-caller-identity --region eu-west-1 >/dev/null
    if test ! -e "$HOME/.edgeforager/profile.json"; then
      ./edgeforager setup --non-interactive --model bedrock-ergo --no-decision-model --markets stocks --stocks NVDA --hacker-news false --rss "" --mandate "Review a single NVDA observation. Do not infer a trend from one price."
    fi' < "$archive"
fi
case "$action" in
  start|dashboard)
    echo "Open http://127.0.0.1:$port/ after the dashboard starts. Ctrl+C closes the tunnel."
    echo 'In another local terminal use trial.sh probe and trial.sh scan for billable Ergo requests.'
    echo 'To stop compute and delete trial data run ./deploy/ec2/trial.sh terminate.'
    remote -tt -L "127.0.0.1:$port:127.0.0.1:$port" "$host" "cd ~/edgeforager && ./install.sh --preview=$port" ;;
  shell) remote -tt "$host" ;;
  probe|scan)
    echo 'Billable Amazon Ergo request. AWS may process data globally.' >&2
    if [[ "$action" == probe ]]; then
      remote "$host" 'cd ~/edgeforager && ./edgeforager models probe bedrock-ergo --bedrock-region eu-west-1'
    else
      echo 'The live scan shares the saved research context with AWS. First use can take a few minutes.' >&2
      remote "$host" 'cd ~/edgeforager && ./edgeforager run --live --model bedrock-ergo --bedrock-region eu-west-1'
    fi ;;
  pair) remote -tt "$host" 'cd ~/edgeforager && ./edgeforager alerts pair --qr' ;;
  phone-test)
    # Only a yes/no result crosses the tunnel. Use local owner validation and fixed test copy.
    remote "$host" 'python3 -' <<'PY'
import json, pathlib, sys
cards = pathlib.Path.home() / '.edgeforager/state/cards'
for path in cards.glob('*.json'):
    card = json.loads(path.read_text())
    model = card.get('runtime', {})
    if (card.get('source_mode') == 'live-openshell-a' and card.get('sandbox_checks_matched') is True
        and model.get('model_id') == 'bedrock-ergo' and model.get('fallback_used') is False):
        sys.exit(0)
sys.exit('Complete a verified live Ergo scan first.')
PY
    "$root/edgeforager" alerts status | jq -e '.authorized and .configured' >/dev/null || { echo 'This computer needs a paired Telegram owner.' >&2; exit 1; }
    (set -C; : > "$state/phone-attempt") 2>/dev/null || { echo 'Test already attempted. Check Telegram.' >&2; exit 1; }
    "$root/edgeforager" alerts test ;;
esac
