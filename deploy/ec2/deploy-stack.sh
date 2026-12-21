#!/usr/bin/env bash
# Run once per developer as the platform owner. No access is granted automatically.
set -euo pipefail
export AWS_REGION=eu-west-1 AWS_PAGER=""
[[ $# == 3 ]] || { echo "Usage: $0 STACK_NAME SUBNET_ID CANONICAL_UBUNTU_AMI" >&2; exit 2; }
stack=$1 subnet=$2 image=$3
vpc=$(aws ec2 describe-subnets --subnet-ids "$subnet" --query 'Subnets[0].VpcId' --output text)
ami=$(aws ec2 describe-images --owners 099720109477 --image-ids "$image" --filters Name=state,Values=available --query 'Images[0].Name' --output text)
[[ "$ami" == ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-* ]] || { echo 'Expected an available Canonical Ubuntu 24.04 amd64 server image.' >&2; exit 1; }
aws cloudformation deploy --stack-name "$stack" --template-file "$(dirname "$0")/launch.yaml" \
  --capabilities CAPABILITY_IAM --no-fail-on-empty-changeset \
  --parameter-overrides Vpc="$vpc" Subnet="$subnet" UbuntuImage="$image"
aws cloudformation describe-stacks --stack-name "$stack" --query 'Stacks[0].Outputs[].[OutputKey,OutputValue]' --output table
