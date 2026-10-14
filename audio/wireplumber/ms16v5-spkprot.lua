-- MSI MS-16V5 speaker protection: keep the pilot sink in front of the speakers.
--
-- speakersafetyd measures the voice coils with a 17.6 Hz pilot that the pilot
-- sink (effect_input.ms16v5_spkprot, a filter-chain) mixes in after its own
-- volume. For that:
--
-- * Audio meant for the speakers must go through the pilot sink. When the
--   default audio sink would be the raw speaker sink (a stored or selected
--   choice, e.g. from before the pilot sink existed), use the pilot sink
--   instead. Without the pilot the daemon has no estimate and the kernel keeps
--   the speakers at the capped level anyway.
-- * The raw speaker sink stays at 100 % and unmuted, so the pilot level at the
--   speaker is fixed; the pilot sink's volume is the user's volume.
--
-- The speaker sink is named differently under legacy HDA and SOF (UCM).

log = Log.open_topic ("s-ms16v5-spkprot")

local PILOT = "effect_input.ms16v5_spkprot"
local SPEAKERS = {
  ["alsa_output.pci-0000_00_1f.3.analog-stereo"] = true,
  ["alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Speaker__sink"] = true,
}

SimpleEventHook {
  name = "ms16v5-spkprot/pilot-instead-of-speakers",
  after = { "default-nodes/find-selected-default-node",
            "default-nodes/find-stored-default-node",
            "default-nodes/find-best-default-node" },
  before = { "default-nodes/apply-default-node" },
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-default-node" },
      Constraint { "default-node.type", "=", "audio.sink" },
    },
  },
  execute = function (event)
    local selected = event:get_data ("selected-node")
    if not selected or not SPEAKERS [selected] then
      return
    end

    local available = event:get_data ("available-nodes")
    available = available and available:parse ()
    for _, props in ipairs (available or {}) do
      if props ["node.name"] == PILOT then
        log:info ("default sink: " .. PILOT .. " instead of " .. selected)
        event:set_data ("selected-node", PILOT)
        return
      end
    end
  end
}:register ()

-- Set the speaker sink to 100 % and unmuted unless it already is.
local function pin_speaker_volume (node)
  local name = node.properties ["node.name"]
  if not SPEAKERS [name] then
    return
  end

  for p in node:iterate_params ("Props") do
    local props = p:parse ()
    props = props and props.properties
    if props and props.channelVolumes then
      local volumes = props.channelVolumes
      local full = { "Spa:Float" }
      local pinned = not props.mute
      for i = 1, #volumes do
        table.insert (full, 1.0)
        if volumes [i] ~= 1.0 then
          pinned = false
        end
      end
      if not pinned then
        log:info (node, "speaker sink " .. name .. " to 100 %, unmuted")
        node:set_param ("Props", Pod.Object {
          "Spa:Pod:Object:Param:Props", "Props",
          mute = false,
          channelVolumes = Pod.Array (full),
        })
      end
      return
    end
  end
end

-- The speaker sinks are ACP nodes: a volume change lands on the device's
-- Route, so also look at the sinks again whenever a device's routes change.
local sinks_om = ObjectManager {
  Interest {
    type = "node",
    Constraint { "media.class", "=", "Audio/Sink" },
  }
}
sinks_om:activate ()

SimpleEventHook {
  name = "ms16v5-spkprot/pin-speaker-volume-on-route",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "device-params-changed" },
      Constraint { "event.subject.param-id", "=", "Route" },
    },
  },
  execute = function (event)
    for node in sinks_om:iterate () do
      pin_speaker_volume (node)
    end
  end
}:register ()

SimpleEventHook {
  name = "ms16v5-spkprot/pin-speaker-volume",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
      Constraint { "media.class", "=", "Audio/Sink" },
    },
    EventInterest {
      Constraint { "event.type", "=", "node-params-changed" },
      Constraint { "event.subject.param-id", "=", "Props" },
      Constraint { "media.class", "=", "Audio/Sink" },
    },
  },
  execute = function (event)
    pin_speaker_volume (event:get_subject ())
  end
}:register ()
