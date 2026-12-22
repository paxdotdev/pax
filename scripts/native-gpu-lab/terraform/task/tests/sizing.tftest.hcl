mock_provider "aws" {
  mock_data "aws_security_group" {
    defaults = {
      vpc_id = "vpc-test"
      tags   = { PaxGpuLab = "test" }
    }
  }
  mock_data "aws_vpc_security_group_rules" {
    defaults = { ids = [] }
  }
}

variables {
  task = {
    account = "123456789012", lab = "test", os = "windows", id = "session", issue = "offline"
    ami     = "ami-test", parent = "ami-parent", recipe = "test", promoted = true
    vpc     = "vpc-test", subnet = "subnet-test", group = "sg-test", profile = "profile"
  }
}

run "default_windows_size" {
  command = plan
  variables {
    task = merge(var.task, { expires = timeadd(timestamp(), "2h") })
  }
  assert {
    condition     = aws_instance.task.instance_type == "g4dn.xlarge"
    error_message = "Existing task plans must not opt into the larger instance."
  }
}

run "larger_promoted_windows_guest" {
  command = plan
  variables {
    task = merge(var.task, { expires = timeadd(timestamp(), "2h"), instance_type = "g4dn.2xlarge" })
  }
  assert {
    condition     = aws_instance.task.instance_type == "g4dn.2xlarge"
    error_message = "The task guest must use the explicitly selected trial size."
  }
}

run "reject_larger_linux_guest" {
  command = plan
  variables {
    task = merge(var.task, { expires = timeadd(timestamp(), "2h"), instance_type = "g4dn.2xlarge", os = "linux" })
  }
  expect_failures = [var.task]
}

run "reject_larger_candidate" {
  command = plan
  variables {
    task = merge(var.task, { expires = timeadd(timestamp(), "2h"), instance_type = "g4dn.2xlarge", promoted = false })
  }
  expect_failures = [var.task]
}

run "reject_larger_vendor_runtime" {
  command = plan
  variables {
    task = merge(var.task, {
      expires        = timeadd(timestamp(), "2h")
      instance_type  = "g4dn.2xlarge"
      vendor_runtime = { owner_id = "123456789012", name = "vendor", product_code = "product" }
    })
  }
  expect_failures = [var.task]
}

run "reject_unapproved_size" {
  command = plan
  variables {
    task = merge(var.task, { expires = timeadd(timestamp(), "2h"), instance_type = "g4dn.4xlarge" })
  }
  expect_failures = [var.task]
}
