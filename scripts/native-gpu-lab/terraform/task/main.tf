terraform {
  required_version = ">= 1.10.0, < 2.0.0"
  backend "s3" {}
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "6.66.0"
    }
  }
}

variable "task" {
  type = object({
    account        = string, lab = string, os = string, id = string, issue = string
    ami            = string, parent = string, recipe = string, expires = string
    vpc            = string, subnet = string, group = string, profile = string
    vendor_runtime = optional(object({ owner_id = string, name = string, product_code = string }))
    promoted       = optional(bool, false)
    instance_type  = optional(string, "g4dn.xlarge")
  })
  validation {
    condition = var.task.instance_type == "g4dn.xlarge" || (
      var.task.instance_type == "g4dn.2xlarge" && var.task.os == "windows" &&
      var.task.promoted && var.task.vendor_runtime == null
    )
    error_message = "Only a promoted Windows development task may opt in to g4dn.2xlarge; all other tasks require g4dn.xlarge."
  }
}

provider "aws" {
  profile             = "pax"
  region              = "us-west-2"
  allowed_account_ids = [var.task.account]
  default_tags {
    tags = merge(var.task.vendor_runtime == null ? {} : { PaxTaskMode = "runtime-only" }, {
      Project    = var.task.issue, ManagedBy = "pax-gpu-lab", PaxGpuLab = var.task.lab
      PaxGuestOS = var.task.os, PaxSession = var.task.id, PaxRecipeSHA256 = var.task.recipe
      PaxPurpose = "development-task", PaxSourceAMI = var.task.ami
    })
  }
}

data "aws_ami" "development" {
  owners = [var.task.vendor_runtime == null ? var.task.account : var.task.vendor_runtime.owner_id]
  dynamic "filter" {
    for_each = merge({
      image-id = var.task.ami, architecture = "x86_64", state = "available"
      }, var.task.vendor_runtime == null ? tomap({
        is-public             = "false"
        "tag:PaxRecipeSHA256" = var.task.recipe
        "tag:PaxSourceAMI"    = var.task.parent
        "tag:PaxGpuLab"       = var.task.lab
        "tag:PaxGuestOS"      = var.task.os
        "tag:ManagedBy"       = "pax-gpu-lab"
        }) : tomap({
        name         = var.task.vendor_runtime.name
        product-code = var.task.vendor_runtime.product_code
      }), var.task.promoted ? { "tag:PaxImageStage" = "promoted" } : {}
    )
    content {
      name   = filter.key
      values = [filter.value]
    }
  }
}

data "aws_security_group" "runtime" {
  id = var.task.group
}

data "aws_vpc_security_group_rules" "runtime" {
  filter {
    name   = "group-id"
    values = [var.task.group]
  }
}

data "aws_vpc_security_group_rule" "runtime" {
  for_each               = toset(data.aws_vpc_security_group_rules.runtime.ids)
  security_group_rule_id = each.key
}

resource "aws_instance" "task" {
  ami                                  = data.aws_ami.development.id
  instance_type                        = var.task.instance_type
  subnet_id                            = var.task.subnet
  vpc_security_group_ids               = [data.aws_security_group.runtime.id]
  associate_public_ip_address          = true
  iam_instance_profile                 = var.task.profile
  instance_initiated_shutdown_behavior = "stop"
  metadata_options {
    http_endpoint               = "enabled"
    http_tokens                 = "required"
    http_put_response_hop_limit = 1
    instance_metadata_tags      = "disabled"
  }
  root_block_device {
    encrypted             = true
    volume_type           = "gp3"
    volume_size           = var.task.os == "windows" ? 100 : 80
    delete_on_termination = true
  }
  tags = {
    Name = "${var.task.lab}-task-${substr(var.task.id, 0, 12)}", PaxExpiresAt = var.task.expires
  }
  lifecycle {
    ignore_changes = [associate_public_ip_address]
    precondition {
      condition     = data.aws_security_group.runtime.vpc_id == var.task.vpc && data.aws_security_group.runtime.tags["PaxGpuLab"] == var.task.lab && alltrue([for rule in data.aws_vpc_security_group_rule.runtime : rule.is_egress])
      error_message = "Use the runtime group already verified for this lab."
    }
    precondition {
      condition     = timecmp(var.task.expires, plantimestamp()) > 0 && timecmp(var.task.expires, timeadd(plantimestamp(), "4h")) <= 0
      error_message = "The task expiry must be within the next four hours."
    }
  }
}

output "machine_id" {
  value = aws_instance.task.id
}
