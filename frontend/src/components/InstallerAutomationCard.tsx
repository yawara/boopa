import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  Checkbox,
  FormControlLabel,
  Paper,
  Stack,
  Typography,
} from "@mui/material";

import {
  type InstallerAutomationResponse,
  useGetInstallerAutomationQuery,
  useSetInstallerAutomationMutation,
} from "../services/api";

export function InstallerAutomationCard() {
  const query = useGetInstallerAutomationQuery();
  const [saveConfig, saveState] = useSetInstallerAutomationMutation();
  const [form, setForm] = useState<InstallerAutomationResponse | null>(null);
  const [serverMessage, setServerMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!query.data) {
      return;
    }
    setForm(query.data);
    setServerMessage(null);
  }, [query.data]);

  if (query.isLoading || !form || !query.data) {
    return (
      <Paper component="section" sx={{ p: 4 }}>
        <Typography variant="h6">Loading installer automation defaults...</Typography>
      </Paper>
    );
  }

  const currentForm = form;
  const isDirty =
    currentForm.ubuntuAutoinstallEnabled !== query.data.ubuntuAutoinstallEnabled ||
    currentForm.fedoraKickstartEnabled !== query.data.fedoraKickstartEnabled;

  async function handleSave() {
    if (!isDirty || saveState.isLoading) {
      return;
    }

    setServerMessage(null);
    try {
      await saveConfig(currentForm).unwrap();
    } catch (error) {
      setServerMessage(error instanceof Error ? error.message : "Failed to save installer defaults.");
    }
  }

  return (
    <Paper component="section" sx={{ p: 4 }}>
      <Stack spacing={3}>
        <div>
          <Typography
            color="primary.dark"
            sx={{
              fontSize: "0.75rem",
              fontWeight: 700,
              letterSpacing: "0.16em",
              mb: 0.75,
              textTransform: "uppercase",
            }}
          >
            Installer Automation
          </Typography>
          <Typography component="h2" variant="h5">
            Installer automation defaults
          </Typography>
          <Typography color="text.secondary" sx={{ mt: 1 }}>
            Control whether Ubuntu autoinstall and Fedora kickstart are enabled by default for
            generated UEFI boot assets.
          </Typography>
        </div>

        {serverMessage ? <Alert severity="error">{serverMessage}</Alert> : null}

        <Stack spacing={1}>
          <FormControlLabel
            control={
              <Checkbox
                checked={form.ubuntuAutoinstallEnabled}
                onChange={(event) =>
                  setForm((current) =>
                    current
                      ? {
                          ...current,
                          ubuntuAutoinstallEnabled: event.currentTarget.checked,
                        }
                      : current,
                  )
                }
              />
            }
            label="Enable Ubuntu autoinstall by default"
          />
          <FormControlLabel
            control={
              <Checkbox
                checked={form.fedoraKickstartEnabled}
                onChange={(event) =>
                  setForm((current) =>
                    current
                      ? {
                          ...current,
                          fedoraKickstartEnabled: event.currentTarget.checked,
                        }
                      : current,
                  )
                }
              />
            }
            label="Enable Fedora kickstart by default"
          />
        </Stack>

        <div>
          <Button
            disabled={!isDirty || saveState.isLoading}
            onClick={() => {
              void handleSave();
            }}
            variant="contained"
          >
            Save Installer Defaults
          </Button>
        </div>
      </Stack>
    </Paper>
  );
}
