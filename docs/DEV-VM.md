# The dev VM: Docker on Iskra

Docker runs in a Linux VM of its own (PLAN.md D1, D2), started by `iskra-vmmd` at boot (20 s after
it starts, if Iskra has at least 5 GB of RAM). A first container comes with it: a small .NET web
app, at **`http://docker.iskra:8080`** in Chromium (also linked on its start page).

```
Chromium (apps VM) -> 10.0.2.2:8080 -> iskra-vmm-linux --connect
                                          | Unix socket /var/lib/iskra-vmm/dev-8080.sock (root, 0600)
container <- Docker's port 8080 <- 10.0.2.15:8080 <- iskra-vmm-linux --listen (dev VM)
```

- **Not `localhost:8080`:** Chromium's `localhost` is its own VM. `docker.iskra` is in that VM's
  `/etc/hosts`, for the gateway's address.
- **One port, nothing on the network:** the two VMMs share a Unix socket, so nothing listens on
  Iskra's network addresses. A web page that breaks out of Chromium's VM reaches port 8080 of the
  dev VM (and the internet, as before), not Docker, its socket or other ports of the dev VM.
  **Any web page open in Chromium can also send requests to the app.** That is harmless for this
  one; think of it before another app uses the port.
- **The dev VM has internet access** (the same NAT), so `docker pull` can work. Not tested.
- **Docker's API** is only a Unix socket in the dev VM. Whoever can use it is root there.

## What is in it

| | |
|---|---|
| Kernel | Alpine `linux-virt` 6.18.65, the one Chromium's VM uses |
| `initramfs.img`, 0.7 MiB | BusyBox and three modules: mounts the system |
| `system.sqfs`, 69 MiB, `/dev/vda` | Alpine 3.24, Docker 29, the app's image. Read-only: the VMM refuses writes (`--disk-ro`). Changes go to a tmpfs and are gone at the next start |
| `/var/lib/iskra-vmm/dev-data.img`, 1 GiB, `/dev/vdb` | ext4, formatted at the first start: Docker's images and containers. A file on Iskra's disk, so a new Iskra disk starts with an empty one |
| RAM, CPUs | 512 MiB, 2 |

`apps/iskra-vmm/linux/dev/build-image.sh` builds it (`./iskra build` runs it when its inputs
change). `init` there is PID 1: it starts Docker and the container, and starts `dockerd` again if it
stops. It prints a heartbeat; without one, `iskra-vmmd` starts the VM again, as it does for the
driver VM. A heartbeat means that the VM is alive, not that the app is.

Log: `/var/log/iskra/dev-vm.log`. Off: create `/etc/iskra/no-dev-vm` and restart.

## The welcome app

`apps/iskra-vmm/linux/dev/welcome`: .NET 10, compiled to a native program (NativeAOT) on Microsoft's
`runtime-deps` image; 21 MB in all. It runs as a normal user, with a read-only file system, no
capabilities, 128 MB of memory, 64 processes and one CPU. The page needs nothing from the internet,
and all its values are read in the container when it asks for them (`/api/status`).

To change it, edit the files and build: its image is tagged by its content, so a new one replaces
the old one.

## Measured (2026-12-01)

On a 4-CPU, 6 GB virtual machine under Proxmox (nested VT-x, not the laptop), three Linux VMs
running; one run each:

- From the dev VM's start to the app's answer: 25 s the first time (formats the data disk, loads the
  image), 15 s after its VMM was killed. In plain QEMU on the same host: 4.8 s and 3.3 s.
- A request from the page in Chromium: 48 ms. After the kill, the open page showed a new container
  without a reload, and Chromium could still open a website.
- Memory in use: 3.2 GB for all of Iskra (2.7 GB without the dev VM). CPU when idle, with Chromium
  hidden: 19-20% of one core, as before the dev VM. The target is under 2%
  ([DESKTOP-WAYLAND.md](DESKTOP-WAYLAND.md)).

## Not done
- `docker` and `docker compose` in Iskra's terminal (PLAN.md 4.1); other ports, with approval;
  project folders. There is no way yet to use Docker in this VM from Iskra.
- Rootless Docker: the engine is root **in the dev VM**.
- A data disk that outlives a new Iskra disk; clean shutdown (the VM is killed; ext4's journal
  handles that).
- Pinned versions of Alpine's packages and .NET's images (only the kernel, BusyBox and apk are).
