# Exercise the path filters in ordinary CI, including when Packaging skips a PR.
require "yaml"

workflow = YAML.safe_load_file(File.join(__dir__, "workflows/packaging.yml"))
# Psych reads the unquoted YAML key "on" as true.
events = workflow.fetch("on") { workflow.fetch(true) }
paths = events.fetch("pull_request").fetch("paths")
abort "Packaging paths differ on main and PRs" unless events.dig("push", "paths") == paths
abort "Keep manual packaging available" unless events.key?("workflow_dispatch")

# Smoke-test each CLI archive on its own processor, except Intel on PRs.
mac = workflow.dig("jobs", "cli-macos")
matrix = mac.dig("strategy", "matrix")
unless matrix["target"].sort == %w[aarch64-apple-darwin x86_64-apple-darwin] &&
       matrix["event"] == ['${{ github.event_name }}'] &&
       matrix["exclude"] == [{ "target" => "x86_64-apple-darwin", "event" => "pull_request" }] &&
       mac["runs-on"] == "${{ matrix.target == 'aarch64-apple-darwin' && 'macos-latest' || 'macos-15-intel' }}"
  abort "Run native macOS CLI checks on both processors except Intel on pull requests"
end

def watched?(paths, file)
  paths.any? do |pattern|
    if pattern.end_with?("/**")
      file.start_with?(pattern.delete_suffix("**"))
    else
      File.fnmatch?(pattern, file, File::FNM_PATHNAME)
    end
  end
end

%w[
  packaging/cli/archive.sh .cargo/config.toml Cargo.lock build.rs
  crates/tabletist-db/Cargo.toml crates/tabletist-core/build.rs
  crates/tabletist-cli/src/main.rs crates/tabletist-appkit/src/lib.rs
  .github/workflows/packaging.yml .github/workflows/release.yml
].each do |file|
  abort "Packaging should run for #{file}" unless watched?(paths, file)
end

%w[
  crates/tabletist-db/src/lib.rs crates/tabletist-db/tests/mysql.rs
  crates/tabletist-access/src/lib.rs crates/tabletist-runtime/src/lib.rs
  crates/tabletist-cli/src/help.rs crates/tabletist-cli/tests/standalone.rs
].each do |file|
  abort "Ordinary CI covers #{file}" if watched?(paths, file)
end

# Login start is tried only by the script that refuses a machine in use.
steps = workflow.fetch("jobs").values.flat_map { |job| job.fetch("steps", []) }
marked = steps.select { |step| step.fetch("env", {}).key?("TABLETIST_STARTUP_DISPOSABLE") }
abort "Try login start through the Windows installer" unless marked.size == 1 &&
  marked.first["if"] == "matrix.target == 'x86_64-pc-windows-msvc'" &&
  marked.first["run"].start_with?("packaging/ci/installer-startup-windows.ps1 ")

group = 'packaging-${{ github.event_name }}-${{ github.event.pull_request.number || github.ref }}'
abort "Keep packaging cancellation scoped to one PR or ref per event" unless
  workflow.dig("concurrency", "group") == group && workflow.dig("concurrency", "cancel-in-progress") == true
