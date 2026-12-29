# Check the workflow steps so new caches follow the same rules.
require "yaml"
require "tmpdir"

main = "github.ref == 'refs/heads/main'"
readers = %w[standalone integration-build]
duckdb = "./.github/actions/duckdb-cache"
duckdb_jobs = []
duckdb_saves = 0
Dir.glob(File.join(__dir__, "workflows", "*.yml")).each do |path|
  workflow = File.basename(path)
  YAML.safe_load_file(path).fetch("jobs").each do |job, config|
    config.fetch("steps", []).each do |step|
      action = step.fetch("uses", "").partition("@").first.downcase
      inputs = step.fetch("with", {})
      where = "#{workflow} / #{job} / #{action}"
      case action
      when duckdb
        condition = job == "test" ? "runner.os == 'Linux'" : nil
        unless workflow == "ci.yml" && step["if"] == condition && step["id"] == "duckdb"
          abort "#{where} must restore in Linux CI on PRs and main"
        end
        duckdb_jobs << job
      when "jdx/mr-boxington-action"
        abort "#{where} outside CI" unless workflow == "ci.yml"
        # The pinned action saves on default branch pushes. All other
        # events require explicit opt-in, including same-repository PRs.
        abort "#{where} overrides save policy" if inputs.keys.any? { |k| k.start_with?("save-on-") }
        abort "#{where} unexpected backend" unless inputs.fetch("backend", "github") == "github"
        abort "#{where} must disable incremental caching" unless inputs["incremental"].to_s == "false"
      when "actions/setup-node"
        abort "#{where} must split cache restore and save" if inputs.key?("cache")
      when "actions/cache", "actions/cache/restore", "actions/cache/save", "swatinem/rust-cache"
        abort "#{where} caches release inputs" if workflow == "release.yml"
        abort "#{where} must split cache restore and save" if action == "actions/cache"
        if action == "actions/cache/save"
          if inputs["key"] == '${{ steps.duckdb.outputs.key }}' || inputs["path"] == '${{ runner.temp }}/duckdb-ccache'
            abort "#{where} must only restore DuckDB" unless workflow == "ci.yml" && job == "test"
            duckdb_saves += 1
            expected = "runner.os == 'Linux' && #{main} && steps.duckdb.outputs.hit != 'true' && steps.objects.outputs.built == 'true'"
            unless step["if"] == expected && inputs["key"] == '${{ steps.duckdb.outputs.key }}' &&
                   inputs["path"] == '${{ runner.temp }}/duckdb-ccache'
              abort "#{where} must save compiled objects only on main after a miss"
            end
          elsif workflow != "docs.yml" || job != "build" || inputs["path"] != "~/.npm" ||
                inputs["key"] != '${{ steps.npm.outputs.cache-primary-key }}' ||
                step["if"] != "#{main} && steps.npm.outputs.cache-hit != 'true'"
            abort "#{where} must save only the docs npm cache on main after a miss"
          end
        else
          linux_writer = workflow == "ci.yml" && job == "test" && action == "swatinem/rust-cache"
          condition = linux_writer ? "runner.os == 'Linux'" : nil
          abort "#{where} must restore on PRs" if step["if"] != condition || inputs["lookup-only"]
          next unless action == "swatinem/rust-cache"

          if workflow == "ci.yml" && readers.include?(job)
            abort "#{where} must only restore" unless inputs["save-if"] == "false"
          elsif inputs["save-if"] != "${{ #{main} }}"
            abort "#{where} must save only on main"
          end
        end
      end
    end
  end
end

unless duckdb_jobs.sort == (readers + ["test"]).sort && duckdb_saves == 1
  abort "All Linux test jobs must restore the C++ cache and only workspace tests may save it"
end
restore = YAML.safe_load_file(File.join(__dir__, "../", duckdb, "action.yml"))
actions = restore.fetch("runs").fetch("steps").filter_map { |step| step["uses"] }
abort "DuckDB readers may only restore" unless actions == ["actions/cache/restore@v4"]

# Changing an unrelated dependency must leave the compiler cache reachable.
compiler = restore.fetch("runs").fetch("steps").find { |s| s["id"] == "compiler" }
Dir.mktmpdir do |dir|
  output = File.join(dir, "output")
  env = { "RUNNER_ARCH" => "X64", "RUNNER_TEMP" => dir, "GITHUB_OUTPUT" => output,
          "GITHUB_ENV" => File.join(dir, "env") }
  key_for = lambda do |other, duck|
    File.write(File.join(dir, "Cargo.lock"), <<~TOML)
      [[package]]
      name = "other"
      checksum = "#{other}"
      [[package]]
      name = "libduckdb-sys"
      checksum = "#{duck}"
    TOML
    system(env, "python3", "-c", compiler.fetch("run"), chdir: dir, exception: true)
    File.readlines(output).last
  end
  key = key_for.call("a", "b")
  abort "A Rust dependency invalidated DuckDB" unless key == key_for.call("c", "b")
  abort "DuckDB upgrade reused its old key" if key == key_for.call("a", "d")
end

# A shared cache key only helps if Cargo also sees the same build profile.
jobs = YAML.safe_load_file(File.join(__dir__, "workflows/ci.yml")).fetch("jobs")
driver = "${{ runner.os == 'Linux' && 'cargo' || 'mbx' }}"
keys = (readers + ["test"]).to_h do |job|
  steps = jobs.fetch(job).fetch("steps")
  cache = steps.find { |s| s["uses"]&.start_with?("Swatinem/rust-cache@") }
  abort "Missing Rust cache in #{job}" unless cache
  commands = steps.filter_map { |s| s["run"] }
  commands = File.readlines(File.join(__dir__, "integration.sh")) if job == "integration-build"
  unless commands.any? { |line| line.sub(driver, "cargo").match?(%r{cargo test .*--config \.github/ci-tests\.toml}) }
    abort "#{job} must use the shared Linux test profile"
  end
  [job, cache.fetch("with").fetch("shared-key")]
end
key = keys.fetch("standalone")
abort "Integration caches differ" unless key == keys.fetch("integration-build")
unless keys.fetch("test") == key
  abort "Linux tests must populate the shared integration cache"
end

# The quality and workspace builds need separate cache generations.
%w[quality test].each do |job|
  steps = jobs.fetch(job).fetch("steps")
  cache = steps.find { |s| s["uses"]&.start_with?("jdx/mr-boxington-action@") }
  condition = job == "test" ? "runner.os != 'Linux'" : nil
  generation = job == "test" ? "workspace-v1" : "quality-v1"
  unless cache && cache["if"] == condition && cache.dig("with", "cache-generation") == generation
    abort "Unexpected mbx cache in #{job}"
  end
end

# A keyring rerun with the default profile rebuilds dependencies inside its
# two-minute timeout. Keep the native workload on the runtime profile too.
profile = "--config .github/ci-tests.toml"
workspace = jobs.fetch("test").fetch("steps").filter_map { |s| s["run"] }
tests = workspace.find { |cmd| cmd.start_with?("#{driver} test --locked --workspace --all-targets") }
keyring = workspace.find { |cmd| cmd.include?("native_store_round_trip") }
abort "macOS workspace profile missing" unless tests&.include?("runner.os != 'Windows' && '#{profile}'")
abort "macOS keyring profile differs" unless keyring&.include?("runner.os == 'macOS' && '#{profile}'")
native = jobs.fetch("standalone-macos").fetch("steps").filter_map { |s| s["run"] }
native << File.read(File.join(__dir__, "../packaging/ci/standalone-macos.sh"))
%w[tabletist-runtime standalone_native].each do |suite|
  unless native.any? { |cmd| cmd.lines.any? { |line| line.include?("cargo test --locked #{profile}") && line.include?(suite) } }
    abort "Missing macOS test profile for #{suite}"
  end
end
