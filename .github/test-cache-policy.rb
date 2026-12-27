# Check the workflow steps so new caches follow the same rules.
require "yaml"

main = "github.ref == 'refs/heads/main'"
readers = %w[standalone integration-build]
Dir.glob(File.join(__dir__, "workflows", "*.yml")).each do |path|
  workflow = File.basename(path)
  YAML.safe_load_file(path).fetch("jobs").each do |job, config|
    config.fetch("steps", []).each do |step|
      action = step.fetch("uses", "").partition("@").first.downcase
      inputs = step.fetch("with", {})
      where = "#{workflow} / #{job} / #{action}"
      case action
      when "actions/setup-node"
        abort "#{where} must split cache restore and save" if inputs.key?("cache")
      when "actions/cache", "actions/cache/restore", "actions/cache/save", "swatinem/rust-cache"
        abort "#{where} caches release inputs" if workflow == "release.yml"
        abort "#{where} must split cache restore and save" if action == "actions/cache"
        if action == "actions/cache/save"
          unless step["if"] == "#{main} && steps.npm.outputs.cache-hit != 'true'"
            abort "#{where} must save only on main after a miss"
          end
        else
          abort "#{where} must restore on PRs" if step.key?("if") || inputs["lookup-only"]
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

# A shared cache key only helps if Cargo also sees the same build profile.
jobs = YAML.safe_load_file(File.join(__dir__, "workflows/ci.yml")).fetch("jobs")
keys = (readers + ["test"]).to_h do |job|
  steps = jobs.fetch(job).fetch("steps")
  cache = steps.find { |s| s["uses"]&.start_with?("Swatinem/rust-cache@") }
  abort "Missing Rust cache in #{job}" unless cache
  commands = steps.filter_map { |s| s["run"] }
  commands = File.readlines(File.join(__dir__, "integration.sh")) if job == "integration-build"
  unless commands.any? { |line| line.match?(%r{cargo test .*--config \.github/linux-tests\.toml}) }
    abort "#{job} must use the shared Linux test profile"
  end
  [job, cache.fetch("with").fetch("shared-key")]
end
key = keys.fetch("standalone")
abort "Integration caches differ" unless key == keys.fetch("integration-build")
unless keys.fetch("test") == "${{ runner.os == 'Linux' && '#{key}' || 'test' }}"
  abort "Linux tests must populate the shared integration cache"
end
