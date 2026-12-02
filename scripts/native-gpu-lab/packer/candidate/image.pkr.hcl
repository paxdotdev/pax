packer {
  required_version = "= 1.16.1"
  required_plugins {
    amazon = {
      version = "= 1.8.3"
      source  = "github.com/hashicorp/amazon"
    }
  }
}

variable "plan" {
  type = string
}

locals {
  plan = jsondecode(file(var.plan))
  pin  = jsondecode(file("${abspath(path.root)}/../../pins/vendor-candidates.json"))[local.plan.os]
  tags = {
    Project         = "PAX-1078", ManagedBy = "pax-gpu-lab", PaxGpuLab = local.plan.lab
    PaxRecipeSHA256 = local.plan.recipe, PaxGuestOS = local.plan.os
    PaxSourceAMI    = local.pin.ami_id, PaxImageStage = "candidate"
  }
  run_tags = merge(local.tags, {
    PaxPurpose = "image-build", PaxExpiresAt = local.plan.expires, PaxSession = local.plan.id
  })
}

source "amazon-ebs" "candidate" {
  profile = "pax"
  region  = "us-west-2"
  source_ami_filter {
    owners = [local.pin.owner_id]
    filters = {
      image-id     = local.pin.ami_id, name = local.pin.name, product-code = local.pin.product_code
      architecture = "x86_64", virtualization-type = "hvm", root-device-type = "ebs"
    }
  }
  ami_name                    = "${local.plan.lab}-dev-${local.plan.os}-${substr(local.plan.recipe, 0, 12)}-{{timestamp}}"
  instance_type               = "g4dn.xlarge"
  vpc_id                      = local.plan.vpc
  subnet_id                   = local.plan.subnet
  security_group_id           = local.plan.group
  iam_instance_profile        = local.plan.profile
  associate_public_ip_address = true
  communicator                = "none"
  ssh_keypair_name            = ""
  imds_support                = "v2.0"
  # A stopped Windows builder can finish imaging well after EC2 registers the AMI.
  aws_polling {
    delay_seconds = 15
    max_attempts  = 480
  }
  metadata_options {
    http_tokens = "required"
  }
  launch_block_device_mappings {
    device_name           = "/dev/sda1"
    volume_size           = local.plan.os == "windows" ? 100 : 80
    volume_type           = "gp3"
    encrypted             = true
    delete_on_termination = true
  }
  tags            = local.tags
  snapshot_tags   = local.tags
  run_tags        = local.run_tags
  run_volume_tags = local.run_tags
}

build {
  sources = ["source.amazon-ebs.candidate"]
  provisioner "shell-local" {
    environment_vars = ["PAX_CANDIDATE_PLAN=${abspath(var.plan)}"]
    inline           = ["python3 -B '${abspath(path.root)}/../../tools/candidate.py' provision"]
  }
  post-processor "manifest" {
    output     = "${dirname(abspath(var.plan))}/packer-manifest.json"
    strip_path = true
  }
}
